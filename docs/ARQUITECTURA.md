# Cómo está hecho

```mermaid
flowchart LR
  V["kratos.exe<br/>ventana, como administrador"] -->|clic de la persona| W[Windows]
  V -->|escribe reglas| D[("kratos.db<br/>solo administradores")]
  S["kratos-servicio.exe<br/>SYSTEM"] -->|lee reglas, anota red| D
  S -->|repite los bloqueos| W
  W -->|eventos de red del kernel| S
  V -.->|solo si preguntas| I[IA elegida]
```

La ventana y el servicio no se hablan entre sí: comparten una base de datos que solo pueden abrir SYSTEM y los administradores. Así no hay un canal de órdenes que otro programa pueda aprovechar. Si el servicio no está activo, la ventana hace su trabajo mientras esté abierta.

## Dónde está cada cosa

| Archivo de `kratos-core` | Qué hace |
|---|---|
| `procesos.rs` | Lista procesos, busca ocultos, detiene y da el nivel de alerta |
| `firma.rs` | Firma Authenticode, incluida la de catálogo |
| `servicios.rs` | Servicios y drivers, y la lista de los esenciales |
| `inicio.rs` | Registro, carpeta Inicio y tareas programadas |
| `puertos.rs` | Puertos, conexiones y riesgo |
| `etw.rs` | Eventos de red y DNS que entrega Windows |
| `motor.rs` | Lo que corre de fondo: junta el tráfico y vigila los bloqueos |
| `reglas.rs` | Aplica, repite y deshace bloqueos |
| `db.rs` | Historial, reglas y registro en SQLite |
| `ia.rs` | Proveedores, claves, preguntas y citas |
| `conocidos.rs` | Fichas de programas que funcionan sin internet |
| `util.rs` | Rutas, fechas, permisos de la carpeta de datos y limpieza de datos personales |

En `kratos-gui`, `datos.rs` tiene los hilos que leen Windows, `vista.rs` dibuja las secciones y `tema.rs` define colores y letras.

## Red

Windows publica cada envío y recepción por ETW, con los proveedores `Microsoft-Windows-Kernel-Network` y `Microsoft-Windows-DNS-Client`. `motor.rs` suma los bytes por minuto, programa y destino, y guarda cada 3 segundos. Se borra lo que pasa de 30 días.

## Bloqueos

| Tipo | Qué cambia en Windows | Cada cuánto se revisa |
|---|---|---|
| Servicio | Arranque en Deshabilitado | 1 minuto |
| Inicio | `StartupApproved`, igual que el Administrador de tareas | 1 minuto |
| Tarea | Tarea desactivada | 1 minuto |
| Programa | Nada: Kratos lo cierra al verlo | 3 segundos |
| Red y puerto | Regla del firewall de Windows | No hace falta |

`reglas.rs` guarda el estado original antes de cambiar nada. Si el cambio falla, borra la regla.

## Datos

- `C:\ProgramData\Kratos\kratos.db`: historial, reglas y registro.
- `%APPDATA%\Kratos\ia.json`: configuración de la IA. Las claves van cifradas con DPAPI, que solo abre tu usuario de Windows.
- `C:\Program Files\Kratos`: los programas.

## Driver

No existe todavía. Las condiciones para hacerlo están en [`driver/README.md`](../driver/README.md).
