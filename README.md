# Kratos

Mira qué corre en tu Windows, a dónde se conecta cada programa y qué se abre solo, y frénalo. Hecho en Rust para Windows 10 y 11 de 64 bits.

*Kratos is an open source process, network and startup manager for Windows, written in Rust. The interface is in Spanish; issues and pull requests in English are welcome.*

![Inicio automático en Kratos, con datos de ejemplo](docs/capturas/inicio.png)

> **Versión temprana.** Kratos cambia servicios, tareas, inicio y firewall. Todo bloqueo se puede deshacer, pero lee cada aviso antes de aceptar.

## Qué hace

| Sección | Para qué sirve |
|---|---|
| Procesos | Todo lo que corre, con ruta real, firma digital, usuario y quién lo abre. Busca procesos ocultos. |
| Red | Cuánto envía y recibe cada programa, a dónde y a qué hora. Guarda 30 días y exporta a CSV. |
| Puertos | Qué está abierto, qué programa lo abrió y qué tan expuesto queda. |
| Servicios | Qué hace cada uno, dónde está y si es esencial. También lista los drivers del kernel. |
| Inicio automático | Registro, carpeta Inicio y tareas programadas. |
| Bloqueos | Lo que has frenado, con botón para deshacer. Si un programa se reactiva, Kratos lo frena otra vez. |
| Ajustes | Elegir la IA que explica qué es cada cosa. Es opcional. |

## Instalar

Descarga `Instalar-Kratos.exe` desde **Releases** y ábrelo. No tiene firma comercial, así que Windows avisará de "editor desconocido"; puedes comparar la huella con el archivo `SHA256.txt` de la misma versión:

```powershell
Get-FileHash .\Instalar-Kratos.exe
```

Para actualizar, cierra Kratos e instala encima: se conservan el historial y los bloqueos. Al desinstalar, Kratos pregunta si quieres deshacer los bloqueos.

## Privacidad

- No envía estadísticas, no se actualiza solo y no busca versiones nuevas.
- El historial de red queda en tu equipo, en `C:\ProgramData\Kratos`, donde solo entran administradores.
- Solo se conecta a internet si le preguntas a una IA en línea. Antes te muestra los datos exactos, sin tu nombre de usuario en las rutas.
- Si la IA busca en internet, su proveedor recibe también esas búsquedas.

## IA

| IA | Modelo | Razonamiento | Busca en internet |
|---|---|---|---|
| OpenAI | `gpt-6.1-terra` | Ninguno a Máximo | Sí |
| DeepSeek | `deepseek-flash` o `deepseek-v4-pro` | Ninguno, Bajo, Alto, Máximo | Sí |
| Claude, local u otra compatible con OpenAI | El que escribas | No se ajusta | No |

Las IA en línea necesitan tu propia clave de API y cobran a tu cuenta. La clave se guarda cifrada con tu usuario de Windows. La IA explica y da pasos; no puede detener ni cambiar nada.

## Lo que conviene saber

- El contenido del tráfico va cifrado: se ve cuánto y a dónde, no qué.
- Los tamaños no incluyen encabezados ni reenvíos, así que suman menos que los de tu proveedor de internet.
- El nombre de cada destino sale del DNS de Windows. Si un navegador usa su propio DNS cifrado, aparece solo la IP.
- "Impedir que se abra" cierra el programa unos 3 segundos después de que aparece. No es instantáneo.
- La búsqueda de procesos ocultos encuentra algunos casos. Un rootkit en el kernel puede engañarla.
- Kratos se niega a detener procesos críticos y a cambiar drivers, servicios esenciales y los de Microsoft Defender.
- Cortar la red de un programa de Windows sí se puede, con una advertencia.

## Compilar

Necesitas Windows de 64 bits y:

1. **Rust**, desde [rustup.rs](https://rustup.rs). La primera vez descarga sola la versión que fija `rust-toolchain.toml`.
2. **Herramientas de C++ de Visual Studio** (Build Tools, opción "Desarrollo para el escritorio con C++"). El instalador de Rust ofrece ponerlas. Hacen falta para enlazar y para compilar SQLite.
3. **[NSIS 3](https://nsis.sourceforge.io)**, solo si quieres crear el instalador.

Con el repositorio clonado, abre una terminal en su carpeta y ejecuta:

```powershell
.\compilar.bat
```

| Resultado | Dónde queda |
|---|---|
| La ventana | `target\release\kratos.exe` |
| El servicio | `target\release\kratos-servicio.exe` |
| El instalador, si tienes NSIS | `instalador\Instalar-Kratos.exe` |

Puedes abrir `kratos.exe` sin instalar nada. Pedirá permiso de administrador y vigilará mientras esté abierto. Para trabajar en el código:

```powershell
cargo build
cargo test
```

Ejecuta las pruebas en una consola de administrador: escriben en el registro y borran lo que crean.

### Desde Linux

También compila con MinGW, aunque ahí no se puede usar:

```bash
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64 nsis
cargo build --release --target x86_64-pc-windows-gnu
makensis -INPUTCHARSET UTF8 -DBIN=../target/x86_64-pc-windows-gnu/release instalador/kratos.nsi
```

## Comandos del servicio

En una consola de administrador, dentro de `C:\Program Files\Kratos`:

| Comando | Qué hace |
|---|---|
| `kratos-servicio instalar` | Instala e inicia el servicio |
| `kratos-servicio desinstalar` | Lo detiene y lo quita |
| `kratos-servicio restaurar` | Deshace todos los bloqueos sin abrir la ventana |

## Si algo falla

- **Red muestra un mensaje rojo:** ábrelo como administrador. Si sigue igual, reinicia Windows.
- **No carga la ventana:** Kratos necesita OpenGL 2 o superior. En algunas máquinas virtuales y escritorios remotos no está.
- **Un programa dejó de funcionar:** ve a **Bloqueos** y pulsa **Deshacer**.
- **El antivirus lo marca:** Kratos cierra procesos y cambia el inicio, y eso se parece a lo que hace el malware. Revisa el código, compílalo tú o abre un issue.

## Aportar

Lee [CONTRIBUTING.md](CONTRIBUTING.md) y el [mapa del código](docs/ARQUITECTURA.md). Para fallas de seguridad, [SECURITY.md](SECURITY.md). Los cambios de cada versión están en [CHANGELOG.md](CHANGELOG.md).

## Licencia

[MIT](LICENSE). Las bibliotecas que usa tienen [sus propias licencias](LICENCIAS-DE-TERCEROS.md).
