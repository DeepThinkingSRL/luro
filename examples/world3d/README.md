# Tres juegos 3D para abrir y editar

Los vídeos MP4 se guardan con Git LFS. Si al clonar el repositorio solo recibes los punteros, instala Git LFS y ejecuta `git lfs pull --include="examples/world3d/**/*.mp4"` desde la raíz. Puedes editar las escenas sin descargar los vídeos.

En Windows puedes hacer doble clic en [Editar Santuario](Editar%20Santuario.cmd) o [Jugar Santuario](Jugar%20Santuario.cmd). Los accesos usan la compilación local de depuración. Si no existe, ejecutan Cargo. Tras cambiar el código Rust usa los comandos de abajo para recompilar.

Desde la raíz del repositorio, ejecuta una de las siguientes demos. Los archivos `.lscene` contienen el relieve, la pintura del suelo, las luces, los personajes y las reglas. Los tres se abren sin instalar Blender. Desde la raíz del repositorio también puedes usar **Proyectos** en el editor para elegir una de las tres miniaturas.

## La tercera luz · Cortometraje de cinco minutos

[Ver en 1080p](sanctuary/La-tercera-luz/La-tercera-luz.mp4) · [Ver en 720p](sanctuary/La-tercera-luz/La-tercera-luz-720p.mp4) · [Editar las cinco escenas](sanctuary/La-tercera-luz/README.md)

Kaze reconoce en un cristal la señal que usaba su hermana para llamar a su puerta. La búsqueda empieza en un santuario y continúa en el lecho de un río seco.

## El último guardián · Estudio audiovisual

[Español](sanctuary/Guardian-es.mp4) · [Inglés](sanctuary/Guardian-en.mp4) · [Editar el montaje](Editar%20Guardian.cmd) · [Guía](../../docs/ESTUDIO_AUDIO.md)

[![Kaze en el plano de diálogo](sanctuary/guardian.png)](sanctuary/Guardian-es.mp4)

Las dos escenas guardan las voces ya generadas. La versión española usa [este montaje](sanctuary/guardian-shots.json) y [este guion sonoro](sanctuary/guardian-score.json).

## Duelo de Kaze y Yoru

[Ver el duelo con sonido](sanctuary/Duelo-Final.mp4) · [Editar Duelo](Editar%20Duelo.cmd) · [Ver las animaciones de Kaze](sanctuary/Kaze.mp4)

[![Impacto de la nova](sanctuary/duel.png)](sanctuary/Duelo-Final.mp4)

Abre **Animador → Cine y video** y pulsa **Previsualizar**. La [secuencia](sanctuary/scenes/duel.lscene) y el juego son archivos independientes. Puedes reutilizar la [dirección en JSON](sanctuary/direction.json) y los [39 modelos de la biblioteca](../../docs/STUDIO_3D.md).

## Santuario de las Nubes · Aventura

![Kaze en la entrada del santuario](sanctuary/preview.png)

```bash
cargo run -p luro-cli -- play examples/world3d/sanctuary/scenes/main.lscene
```

Sigue el camino de faroles, recoge los cristales y busca a los guardianes. Usa **WASD** para moverte, **Espacio** para saltar, **Shift** para correr, **F** para encadenar tres ataques, **V** para bloquear, **C** para esquivar y **E** para interactuar. Pulsa **X** para protegerte, **R** para lanzar una nova o **Z** para encadenar rayos.

![Escudo, nova y rayo en una partida](sanctuary/skills.png)

Esta aventura parte de `forest` + `adventure` con semilla `79`. La semilla genera el paisaje base. La escena guarda por separado el trabajo artístico posterior, incluida la cámara sobre el hombro. En [art/blender](sanctuary/art/blender) tienes el personaje, la pagoda, el arco, el árbol y el farol en formato editable. Exporta tu revisión a GLB en [assets/models](sanctuary/assets/models) y pulsa **Assets → Refrescar** para ver los cambios. Usa un nombre nuevo si quieres conservar ambas versiones.

La imagen es una captura de Luro con la cámara del jugador, sin la interfaz. También puedes ver la [vista general](sanctuary/overview.png) y el [mapa](sanctuary/map.png) que recibió el cliente MCP.

## Oasis · Aventura

![Aventura entre palmeras y ruinas](oasis/preview.png)

```bash
cargo run -p luro-cli -- play examples/world3d/oasis/scenes/main.lscene
```

Muévete con **WASD**, salta con **Espacio** y ataca con **F**. Recoge los cristales y el cofre, y derrota a los dos guardianes. Usa **E** cerca del aldeano para hablar o junto al portal para viajar a la arena clásica.

## Neón · FPS

![La arena desde la cámara del jugador](neon/preview.png)

```bash
cargo run -p luro-cli -- play examples/world3d/neon/scenes/main.lscene
```

Avanza o retrocede con **W/S**. Gira con **A/D**, salta con **Espacio** y dispara plasma con **F**. Reúne los seis núcleos y elimina a los cuatro centinelas. La cámara de este prototipo gira en horizontal. El parámetro `first_person = "true"` del controlador `luro.movement.fps_3d` activa esta vista.

## Crear una variante

1. Abre una demo con `cargo run -p luro-editor -- examples/world3d/oasis`.
2. En **Copiloto IA → Nuevo 3D**, elige un ambiente y un modo. Usa **Revertir** para regresar a la escena anterior o **Aceptar** para conservar la variante en el editor.
3. Pulsa **Play** para probarla. **Stop** vuelve al modo de edición. **Ctrl+S** guarda en el archivo abierto. Para conservar intacta la demo, genera un proyecto en otra carpeta con la CLI o el MCP.

Las imágenes de Oasis y Neón son capturas directas de `luro_preview_3d`. Para repetir la distribución, usa la [guía MCP](../../docs/MCP_GUIDE.md) con semilla `42` y los pares `oasis` + `adventure` o `neon` + `fps`. Cambiar la semilla varía el terreno y la decoración. Los objetivos y la ruta central conservan su posición.
