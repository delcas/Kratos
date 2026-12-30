# Driver de Kratos (sin empezar)

Esta carpeta está reservada para el modo avanzado. Hoy Kratos no tiene código propio en el kernel.

Reglas acordadas para cuando se haga:

1. Acepta pocas órdenes fijas: avisar, bloquear y detener. Nunca leer ni escribir memoria libremente.
2. Solo le habla el servicio de Kratos, y el driver revisa cada orden.
3. Se niega a tocar procesos críticos de Windows.
4. Todo queda registrado.
5. La IA y la conexión a internet nunca llegan al driver.
6. Arranque manual, nunca automático, y primero en máquina virtual.

Para uso propio se firma con un certificado de prueba y se activa el modo de prueba de Windows, que suele exigir apagar Secure Boot. Para repartirlo ya firmado hace falta una cuenta en el portal de hardware de Microsoft y un certificado EV.
