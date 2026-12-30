# Cómo aportar

Sirven los reportes de errores, las ideas, las fichas de programas y el código. Se puede escribir en español o en inglés; la interfaz y el código están en español.

## Antes de empezar

Para un cambio grande, abre primero un issue y cuenta la idea, así nadie trabaja de más. Los arreglos pequeños pueden ir directo en un pull request.

## Preparar el equipo

Los requisitos y los pasos para compilar están en el [README](README.md#compilar). El [mapa del código](docs/ARQUITECTURA.md) explica dónde está cada cosa.

## Enviar un cambio

1. Haz un fork y crea una rama.
2. Haz el cambio, con una prueba si toca la lógica.
3. Ejecuta lo mismo que revisa GitHub:

   ```powershell
   cargo fmt --all
   cargo clippy --all-targets -- -D warnings
   cargo test
   ```

4. Abre el pull request y cuenta qué cambia, por qué y en qué Windows lo probaste.

Las pruebas necesitan una consola de administrador. Escriben entradas propias en la lista de inicio de Windows (`KratosPrueba` y `KratosPrueba2`) y las borran al terminar. Si prefieres no tocar tu equipo, usa una máquina virtual.

## Aporte fácil: una ficha

`crates/kratos-core/src/conocidos.rs` tiene la explicación corta de cada programa conocido. Agregar uno es una línea:

```rust
("programa.exe", Hace::Opcional, "Qué hace, en una o dos frases claras."),
```

- `Falta`: Windows lo necesita.
- `Opcional`: se puede quitar sin dañar Windows.
- `Actualizador`: solo busca actualizaciones. Di qué se pierde si se bloquea.

Pon en el pull request un enlace al fabricante o a Microsoft que lo confirme.

## Reglas que no cambian

- **Todo se deshace.** Un bloqueo guarda cómo estaba Windows antes de cambiarlo.
- **La persona decide.** Nada se detiene ni se bloquea sin su clic. La IA solo explica.
- **Sin conexiones escondidas.** Kratos no envía estadísticas ni se actualiza solo.
- **El servicio no recibe órdenes.** Corre con permisos altos, así que no abre puertos ni canales para otros programas.
- **Ante la duda, no se toca.** Si no se puede confirmar que algo es seguro de cerrar, Kratos se niega.
- **Nada para esconderse o atacar.** No se aceptan cambios para ocultar procesos, desactivar antivirus o saltarse la firma de drivers.

## Licencia

Al enviar un cambio aceptas publicarlo con la [licencia MIT](LICENSE) del proyecto.
