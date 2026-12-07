# Picapiedras Egg Defense (2D · Built with `luro-mcp`)

Juego arcade 2D construido de cero con **Luro Engine** a través del servidor **`luro-mcp`**.

![Preview](./preview.png)

## Mecánica
- Conduces un vehículo prehistórico de madera estilo Picapiedras con cañón frontal y **5 huevos grandes** en la canasta trasera.
- Bandadas infinitas de pájaros vuelan de **derecha a izquierda**.
- Apunta el cañón dentro del arco frontal-vertical (`8°–85°`) y dispara bombas parabólicas para derribarlos y acumular **puntos infinitos** (`+100` por pájaro, oleadas crecientes).
- Si un pájaro supera la línea vertical del cañón (`x <= -2.78`), el cañón ya no puede alcanzarlo: el pájaro **baja en picada, toma uno de los huevos y sale volando hacia la izquierda con el huevo en sus garras**.
- Solo pierdes cuando **te quitan los 5 huevos Y todos los pájaros que se los llevan salen de la pantalla**.

## Controles
- **Apuntar cañón:** `W` / `S` o `↑` / `↓` (o joystick táctil)
- **Disparar bomba:** `Espacio`, `F` o Clic Izquierdo (o botón `DISPARAR`)
- **Reintentar tras derrota:** `E` o `Espacio`

## Cómo jugar o editar
```bash
# Jugar directamente (Standalone Runtime)
cargo run -p luro-cli -- play examples/picapiedras_egg_defense/scenes/main.lscene

# Abrir y editar en Luro Editor
cargo run -p luro-editor -- examples/picapiedras_egg_defense/scenes/main.lscene
```
