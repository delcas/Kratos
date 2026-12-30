# Seguridad

Kratos corre como administrador y su servicio como SYSTEM, así que una falla aquí es seria.

## Avisar de una falla

No abras un issue público. En GitHub, entra a **Security** y luego a **Report a vulnerability**: el aviso le llega solo a quien mantiene el proyecto. Cuenta la versión, los pasos y qué lograría un atacante.

Solo se corrige la última versión publicada.

## Qué cuenta como falla

- Que un programa sin permisos de administrador logre cambiar las reglas, leer el historial o usar el servicio para ganar permisos.
- Que Kratos envíe datos que no mostró antes, o que se pueda leer la clave de API desde otra cuenta sin permisos.
- Que una respuesta de la IA o el nombre de un proceso logre ejecutar algo.

## Límites conocidos

- Quien ya es administrador puede cerrar Kratos o cambiar sus datos.
- Un rootkit en el kernel puede ocultarle procesos y tráfico.
- Los nombres de los destinos salen del DNS y pueden no ser exactos.
- El instalador no tiene firma comercial. Cada versión publicada trae su huella SHA-256 para comprobar la descarga.
