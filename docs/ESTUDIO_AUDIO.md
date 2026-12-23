# Estudio audiovisual

[Ver la versión española](../examples/world3d/sanctuary/Guardian-es.mp4) · [Ver el doblaje inglés](../examples/world3d/sanctuary/Guardian-en.mp4) · [Abrir el montaje en Windows](../examples/world3d/Editar%20Guardian.cmd)

En **El último guardián** puedes cambiar una frase, mover un plano o rehacer la mezcla. Las voces y los fonemas están guardados dentro de las escenas [española](../examples/world3d/sanctuary/scenes/guardian.lscene) e [inglesa](../examples/world3d/sanctuary/scenes/guardian-en.lscene). Para reproducirlas basta la compilación actual del editor.

```powershell
cargo run --locked -p luro-editor -- examples/world3d/sanctuary/scenes/guardian.lscene --studio
```

## Editar a mano

1. Pulsa **Previsualizar**. Haz clic en la regla para ver una pose. **Salir de la toma** libera la cámara. El montaje también está en **Animador → Cine y video**.
2. Arrastra bloques de pose, efectos, voz, música o ambiente. Arrastra un plano intermedio para cambiar el inicio y su corte. En **Planos** puedes mover el final de la secuencia. Si acortas la duración, revisa los bloques que queden fuera.
3. En **Voces y doblaje**, selecciona el idioma del guion y el del audio. Añade una narración o elige un actor de la secuencia. Escribe una frase y ajusta voz, tono, velocidad, ganancia, gestos y mirada. Cada interlocutor conserva su perfil en la escena. Para cambiar el reparto en otro proyecto copia `cast` en su guion.
4. Pulsa **Generar voces y sincronizar**. La tarea se ejecuta en segundo plano. Puedes mover una toma o cambiar su volumen sin sintetizar otra vez. La edición del texto, voz, idioma, tono o velocidad requiere regenerar la voz. Si dos frases del mismo actor se pisan, muévelas, ajusta la velocidad o acorta el texto.
5. Abre **Música, ambiente y mezcla**. Elige el tema y añade las capas que quieras. Pausa y reinicia la previsualización para oír los cambios. Guarda con **Ctrl+S** y exporta a MP4. En [Formato de video](STUDIO_3D.md#video-horizontal-y-vertical) elige horizontal, vertical o ambos en HD o Full HD, a 24, 30 o 60 fps.

## Qué se genera

- **Reparto.** Ocho perfiles combinan tres modelos en español y dos en inglés con ajustes de tono y velocidad. El narrador se mezcla al centro. El diálogo sigue la posición del actor. Los tonos `neutral`, `cinematic`, `happy`, `sad`, `angry`, `whisper` y `shout` modifican la interpretación con prosodia, procesamiento de audio y gestos. Son aproximaciones sintetizadas. La identidad vocal puede variar al cambiar de idioma.
- **Cara.** Piper estima la duración de cada fonema. Luro interpola la apertura y anchura de la boca, mueve las cejas y los ojos, añade parpadeos y gestos de cabeza y brazo. Los siete personajes integrados usan 22 articulaciones y 12 clips. Los GLB anteriores de 17 huesos siguen funcionando con su animación corporal. Para la actuación facial usa los personajes actuales de la biblioteca o crea una variante a partir de una de sus recetas. El rig necesita `Head`, `Mouth`, `Eye.L`, `Eye.R`, `Brow.L` y `Brow.R`, con las proporciones de Luro.
- **Música.** Los temas instrumentales reutilizables `loto`, `aurora` y `eclipse` contienen acordes y melodías propios. Las capas `calm`, `tension` y `combat` comparten pulso. `adaptive` responde a los cortes de espada, impactos, rayos y novas. Superpón dos capas con fundido para pasar de una a otra. `duck` controla qué fracción del volumen musical queda durante una voz.
- **Ambiente.** Las capas `wind`, `rain`, `storm` y `nature` se generan localmente. El espacio se elige por secuencia entre `outdoors`, `interior` y `cave`. Los pasos siguen los clips Walk y Run y su velocidad. Selecciona una superficie por secuencia entre `grass`, `wood`, `stone`, `sand` y `metal`. La cámara controla el panorama estéreo y la atenuación por distancia de voces, pasos y efectos.
- **Salida.** El mezclador estéreo de 44,1 kHz alimenta la previsualización, el reproductor, WAV y MP4. El video requiere FFmpeg con H.264 y AAC en PATH o la ruta en `LURO_FFMPEG`.

## Control por MCP

Usa `luro_direct_3d` para los planos, actores y efectos. Al modificar una escena existente conserva el guion de sonido. Si quitas un actor que habla, elimina o reasigna antes sus frases. El [montaje completo](../examples/world3d/sanctuary/guardian-shots.json) requiere los actores HeroPlayer y Yoru de la escena de ejemplo.

Con `luro_score_3d` y solo `scene_path` puedes consultar el reparto, los textos, los nombres de las pistas y la duración de cada toma. El siguiente ejemplo crea un WAV de prueba sin cambiar la escena. El nombre del archivo debe ser nuevo.

```json
{
  "scene_path": "examples/world3d/sanctuary/scenes/guardian.lscene",
  "preview": true,
  "wav_path": "prueba.wav",
  "score": {
    "source": "es", "language": "en",
    "cast": {"Narrator": "atlas", "HeroPlayer": "sol", "Yoru": "shade"},
    "lines": [
      {"time": 0.2, "text": "El último desafío.", "delivery": "cinematic"},
      {"time": 3.75, "speaker": "Yoru", "text": "¿Qué harías con tanto poder?", "delivery": "angry"},
      {"time": 6.18, "speaker": "HeroPlayer", "text": "Salvaría a mi pueblo.", "translation": "I'd save my village.", "gaze": 0.25, "gesture": 1.2}
    ],
    "theme": "loto", "footsteps": true, "surface": "stone", "room": "outdoors",
    "music": 0.8, "ambience": 0.45, "duck": 0.24,
    "beds": [
      {"time": 0, "duration": 18.2, "kind": "adaptive", "fade": 0.6},
      {"time": 0, "duration": 18.2, "kind": "wind", "gain": 0.4}
    ]
  }
}
```

Enviar `score` sustituye el guion de sonido completo. Quita `preview` para guardar. El [guion sonoro del ejemplo](../examples/world3d/sanctuary/guardian-score.json) contiene la mezcla original. Para doblar una copia de tu escena basta enviar `{"scene_path":"copia.lscene","language":"en"}`. Si falta `translation` se traduce la frase automáticamente. Una traducción explícita permite corregir nombres y matices. Al guardar un doblaje se sustituyen las voces de esa escena. Conserva una copia por idioma para alternar entre versiones sin volver a sintetizarlas.

Revisa fotogramas con `luro_direct_3d` usando `{"scene_path":"copia.lscene","times":[3.9,6.35,6.88,8.9]}`. Para exportar llama a `luro_export_video` con `{"scene_path":"copia.lscene","output_path":"pelicula.mp4","width":1920,"height":1080,"fps":30}`.

## Preparar otra PC

La primera instalación requiere Internet. Desde la raíz ejecuta `python tools/setup_voices.py` con Python 3.12. El script instala Piper, ONNX, CTranslate2 y los segmentadores en `.luro/voices/env`. Descarga los modelos de voz y traducción, y habilita el cálculo de tiempos por fonema. Si cambias la ubicación, usa la misma ruta absoluta en `LURO_VOICES` para el instalador, el servidor MCP y el editor. Después la síntesis, traducción y mezcla funcionan localmente. El repositorio incluye los guiones, los personajes y las tomas de ejemplo. Los modelos descargados se quedan en la carpeta local ignorada por Git.

El instalador utiliza [Piper](https://github.com/OHF-Voice/piper1-gpl), el [catálogo de voces](https://huggingface.co/rhasspy/piper-voices) y los paquetes de traducción [Argos](https://github.com/argosopentech/argospm-index). La traducción español → inglés utiliza OPUS-MT de Jörg Tiedemann y Santhosh Thottingal. Las fichas y archivos README de los modelos contienen sus créditos y condiciones de uso.
