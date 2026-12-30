# Configuración de Krust

Todo se cambia desde Ajustes (<kbd>Ctrl</kbd>+<kbd>,</kbd>), que guarda solo. Para llegar a una opción, escribe su nombre en «Buscar opción» o en el buscador general (<kbd>Ctrl</kbd>+<kbd>Mayús</kbd>+<kbd>P</kbd>).

También puedes editar `config.toml`, en `%APPDATA%\krust`. Los cambios se aplican al volver a abrir Krust, o al momento si Ajustes está abierto. Si el archivo tiene un error, Krust lo avisa y usa los valores por defecto.

[Apariencia](#apariencia) · [Terminal](#terminal) · [Comportamiento](#comportamiento) · [Perfiles](#perfiles) · [Avanzado](#avanzado) · [Secciones](#secciones) · [Atajos](#atajos)

## Apariencia

| Opción | Por defecto | Qué hace |
|---|---|---|
| `tema` | `"sistema"` | `"sistema"`, `"oscuro"` o `"claro"`. |
| `esquema` | `"krust"` | Colores: `"krust"`, `"dracula"`, `"nord"`, `"gruvbox"`, `"tokyo-night"`, `"solarized-oscuro"` o `"solarized-claro"`. Los que no son `"krust"` fijan el tema. |
| `botones` | `"icono-y-texto"` | `"icono-y-texto"`, `"icono"` o `"texto"`. |
| `tamano_interfaz` | `"normal"` | `"compacto"`, `"normal"` o `"comodo"`. No cambia la terminal. |
| `indicadores` | `"tacometro"` | Cómo se ve el Monitor: `"tacometro"`, `"luces"` o `"numero"`. |
| `ancho_pestanas` | `"dinamico"` | `"dinamico"` (según el título) o `"fijo"`. |
| `ancho_pestana` | `160` | Ancho de las pestañas fijas, de 80 a 400 px. |
| `vistas_laterales` | `["sesiones", "agentes", "archivos", "git", "perfiles"]` | Vistas del panel lateral, en orden. |
| `fuente` | `""` | Ruta de una fuente monoespaciada (`.ttf` u `.otf`). Vacío: JetBrains Mono, incluida. |
| `tamano_fuente` | `14` | Tamaño de letra de la terminal, de 8 a 48. |
| `interlineado` | `1.4` | Alto de línea, de 1.0 a 2.5. |
| `margen` | `16` | Espacio entre el borde y el texto, de 0 a 64 px. |
| `cursor_forma` | `"bloque"` | `"bloque"`, `"barra"` o `"subrayado"`. Un programa puede pedir otra. |
| `cursor_parpadeo` | `false` | El cursor parpadea. |

## Terminal

| Opción | Por defecto | Qué hace |
|---|---|---|
| `misma_carpeta` | `false` | Las pestañas nuevas empiezan en la carpeta de la actual. |
| `integracion_shell` | `true` | PowerShell y cmd avisan de su carpeta, que se ve en la pestaña. |
| `lineas_historial` | `10000` | Líneas que se conservan al desplazarse. |
| `carpeta_salida` | `""` | Dónde se crea el archivo al guardar la salida de una terminal. Vacía: en Descargas. |
| `reflujo_lineas` | `true` | Al cambiar el ancho, las líneas largas se vuelven a repartir. |
| `usar_starship` | `true` | Usa Starship en PowerShell, si está instalado. Vale solo dentro de Krust. |

## Comportamiento

| Opción | Por defecto | Qué hace |
|---|---|---|
| `restaurar_sesion` | `true` | Al abrir, recupera pestañas, paneles y carpetas. No la salida. |
| `panel_lateral` | `false` | Muestra el panel lateral al iniciar. |
| `abrir_perfiles` | `"un-clic"` | Cómo se abre un perfil del panel lateral: `"un-clic"` o `"doble-clic"`. |
| `confirmar_cierre` | `true` | Pregunta antes de cerrar algo en uso. |
| `cerrar_sin_preguntar` | `""` | Programas por los que no pregunta, con comas: `"msedge, node"`. |
| `permitir_osc52` | `true` | Los programas pueden copiar al portapapeles, por ejemplo por SSH. Nunca leerlo. |
| `avisos` | `true` | Notifica cuando un agente termina o pide permiso y Krust está detrás. La variable `KRUST_AVISA`, con la que los agentes saben que Krust ya avisa, cambia solo en las terminales nuevas. |
| `aviso_de_comando` | `30` | Avisa al terminar un comando que tardó al menos estos segundos. Con 0, no avisa. |
| `quitar_avisos` | `"una-hora"` | Cuándo sale un aviso de la lista de la campana: `"una-hora"` después de verlo, `"al-abrirlos"` (también al ir a su terminal) o `"nunca"` (quedan los últimos 50 hasta cerrar Krust). Los que no has visto no se quitan, y los de riesgo quedan hasta que los abras o descartes. |
| `revisar_pegado` | `true` | Pregunta antes de pegar un comando que parece peligroso. |
| `vigilar_procesos` | `true` | Avisa si se lanza un programa que parece peligroso. No lo detiene. |
| `visor` | `true` | Con Ctrl+clic, los archivos de texto y las imágenes se ven en Krust. |
| `abrir_archivos` | `"panel"` | Dónde se ven: `"panel"`, junto a la terminal, o `"pestana"`. |
| `editor` | `""` | Programa para los demás archivos: `"code.cmd -g {archivo}:{linea}:{columna}"`. Vacío: el del sistema. |

## Perfiles

| Opción | Por defecto | Qué hace |
|---|---|---|
| `perfil_predeterminado` | `""` | Nombre del perfil de las pestañas nuevas. Vacío: el primero. |
| `perfiles_ocultos` | `[]` | Perfiles detectados que no se ofrecen: `["WSL"]`. |
| `ssh_desde_config` | `true` | Ofrece los servidores de `~/.ssh/config`. |
| `shell` | `""` | Programa que se abre en lugar del shell por defecto. |
| `perfiles` | `[]` | Tus perfiles. Cada uno es una sección `[[perfiles]]`. |
| `servidores` | `[]` | Tus servidores SSH. Cada uno es una sección `[[servidores]]`. |

### `[[perfiles]]`

Con el nombre de un perfil detectado, lo reemplaza.

| Clave | Qué es |
|---|---|
| `nombre` | Cómo sale en los menús. |
| `programa`, `argumentos` | Qué se lanza: `"pwsh.exe"` y `["-NoLogo"]`. |
| `directorio` | Carpeta inicial. Vacío: la personal. |
| `color` | Franja de color en la pestaña: `"#ef4444"`. |
| `conexion` | `"telnet"` o `"serie"`. Sin ella, es un programa. Telnet no cifra lo que escribes. |
| `destino` | Servidor de telnet o puerto serie: `"192.168.1.1"`, `"COM3"`. |
| `puerto` | Puerto de telnet. Sin él, 23. |
| `usuario` | Con el que se entra en telnet, si lo pide. La contraseña se pone en el panel lateral, en «Editar»: la guarda el Administrador de credenciales de Windows, no este archivo. |
| `velocidad` | Baudios del puerto serie. Sin ella, 9600. |
| `retroceso_ctrl_h` | Si al borrar aparece `^H` o no borra, cámbialo (`true` o `false`). |

### `[[servidores]]`

| Clave | Qué es |
|---|---|
| `nombre` | Cómo sale en el panel lateral. |
| `destino` | `"usuario@servidor"`. |
| `puerto` | Sin él, el de `~/.ssh/config` o 22. |
| `llave` | Archivo de la llave privada. Vacío: entra con contraseña. Krust nunca lee la llave. |
| `color` | Franja de color en la pestaña. |
| `grupo` | Con cuáles se junta en el panel lateral: `"Clientes"`. |
| `salto` | Servidor por el que se pasa antes de llegar: `"usuario@puente:22"`. Se le ofrece la misma llave. Para pasar por varios, usa `~/.ssh/config`. |
| `comando` | Se ejecuta al entrar y después queda la terminal. Para Linux y macOS. |
| `mantener_viva` | `true` avisa al servidor cada 30 segundos, para que no corte por inactividad. |
| `comprimir` | `true` comprime lo que se envía. Ayuda en una conexión lenta. |
| `tuneles` | Puertos que se abren con la sesión. Cada uno es una sección `[[servidores.tuneles]]`. |

### `[[servidores.tuneles]]`

Si abres dos sesiones del mismo servidor, los túneles quedan en la primera y la segunda avisa que el puerto está ocupado.

| Clave | Qué es |
|---|---|
| `tipo` | `"local"`: un puerto de tu equipo lleva a uno que ve el servidor. `"remoto"`: al revés. `"socks"`: un proxy en tu equipo que sale por el servidor. |
| `puerto` | El que se abre. |
| `destino` | A dónde lleva: `"localhost:5432"`. En `"socks"` no hace falta. |

## Avanzado

| Opción | Por defecto | Qué hace |
|---|---|---|
| `buscar_actualizaciones` | `true` | Busca una versión nueva en GitHub una vez al día. No descarga nada sin preguntar. |

## Secciones

En `config.toml`, estas secciones van después de las opciones sueltas.

### `[barra]`

Botones de la barra superior. Los ocultos se siguen abriendo con su atajo.

| Clave | Por defecto | Botón |
|---|---|---|
| `buscar` | `true` | Lupa del buscador general |
| `panel_lateral` | `true` | Panel lateral |
| `avisos` | `true` | Campana |
| `monitor` | `true` | Monitor |
| `ajustes` | `true` | Ajustes |

### `[colores_pestanas]`

Color de las pestañas propias de Krust. Vacío: como las demás.

| Clave | Por defecto | Pestaña |
|---|---|---|
| `ajustes` | `"#9b6bff"` | Ajustes |
| `monitor` | `"#14b8a6"` | Monitor |
| `avisos` | `"#e85a9b"` | Avisos |
| `ssh` | `"#f0a030"` | Gestor de SSH |

### `[resaltado]`

Da color a lo que interesa en la salida. Solo cambia lo que el programa muestra sin color, y no actúa en programas a pantalla completa, como vim o htop. No modifica el texto que copias.

| Clave | Por defecto | Qué hace |
|---|---|---|
| `activo` | `false` | Enciende el resaltado |
| `errores` | `true` | `error`, `failed`, `fatal`, `denied`, `fallo` y similares, en rojo |
| `avisos` | `true` | `warning`, `deprecated`, `timeout`, `advertencia` y similares, en ámbar |
| `direcciones` | `true` | Direcciones IPv4 e IPv6 |
| `palabras` | `[]` | Las tuyas, palabras o frases: `[{ texto = "listo", color = "#3fb76b" }]`. Sin `color`, el de acento |

### `[colores]`

Se aplican encima del esquema.

| Clave | Por defecto | Qué cambia |
|---|---|---|
| `fondo` | `""` | Fondo |
| `texto` | `""` | Texto |
| `primario` | `""` | Color de acento |
| `ansi` | `[]` | Los 16 colores de la terminal, todos o ninguno |

### `[prompt]`

El prompt se arma en Ajustes, sección Prompt; necesita Starship.

| Clave | Por defecto | Qué hace |
|---|---|---|
| `activo` | `false` | Usa este prompt en lugar de tu `starship.toml`, que no se toca. |
| `estilo` | `"simple"` | Forma de cada dato. |
| `linea_en_blanco` | `false` | Deja una línea vacía antes de cada prompt. |
| `dos_lineas` | `false` | El comando se escribe debajo de los datos. |
| `nombre_del_lenguaje` | `false` | Muestra el nombre junto al ícono: «node v24.1.0». |
| `simbolo` | `"❯"` | Lo que va antes del comando. |
| `color_simbolo` | `"#4cc38a"` | Su color. |

Los datos que se muestran, su orden y sus colores quedan en `[[prompt.piezas]]`.

## Atajos

Se cambian en Ajustes, sección Atajos. En `config.toml` solo hace falta escribir los que cambian; vacío lo desactiva:

```toml
[atajos]
nueva_pestana = "ctrl+alt+n"
ajustes = ""
```

Teclas: letras, números, `tab`, `izquierda`, `derecha`, `arriba`, `abajo`, `repag`, `avpag`, `mas`, `menos`, `coma`. Hace falta `ctrl` o `alt`.

| Nombre | Por defecto | Acción |
|---|---|---|
| `nueva_pestana` | `ctrl+shift+intro` | Nueva pestaña |
| `reabrir_pestana` | `ctrl+shift+t` | Reabrir la última pestaña cerrada |
| `dividir_derecha` | `ctrl+shift+d` | Dividir el panel a la derecha |
| `dividir_abajo` | `ctrl+shift+e` | Dividir el panel hacia abajo |
| `cerrar_panel` | `ctrl+shift+w` | Cerrar el panel |
| `pestana_siguiente` | `ctrl+tab` | Ir a la pestaña siguiente |
| `pestana_anterior` | `ctrl+shift+tab` | Ir a la pestaña anterior |
| `mover_pestana_izquierda` | `ctrl+shift+pageup` | Mover la pestaña a la izquierda |
| `mover_pestana_derecha` | `ctrl+shift+pagedown` | Mover la pestaña a la derecha |
| `foco_izquierda` | `alt+shift+izquierda` | Ir al panel de la izquierda |
| `foco_derecha` | `alt+shift+derecha` | Ir al panel de la derecha |
| `foco_arriba` | `alt+shift+arriba` | Ir al panel de arriba |
| `foco_abajo` | `alt+shift+abajo` | Ir al panel de abajo |
| `ajustes` | `ctrl+coma` | Abrir los ajustes |
| `monitor` | `ctrl+shift+m` | Monitor de procesador y memoria |
| `avisos` | sin atajo | Ver los avisos |
| `gestor_ssh` | sin atajo | Gestor de SSH |
| `puertos` | sin atajo | Puertos del equipo, en el Monitor |
| `ventana_administrador` | sin atajo | Abrir una ventana como administrador en la carpeta actual |
| `buscar` | `ctrl+shift+f` | Buscar en el historial o en el archivo abierto |
| `panel_lateral` | `ctrl+shift+b` | Mostrar u ocultar el panel lateral |
| `teclado_en_lateral` | `ctrl+shift+l` | Usar el teclado en el panel lateral |
| `paleta_comandos` | `ctrl+shift+p` | Buscador general |
| `ampliar_panel` | `ctrl+shift+z` | Ampliar el panel, o volver a repartir |
| `escribir_en_todos` | `ctrl+shift+x` | Escribir en todos los paneles a la vez |
| `comandos_guardados` | sin atajo | Usar, agregar y editar tus comandos guardados |
| `guardar_salida` | sin atajo | Guardar la salida del panel en un archivo, o dejar de hacerlo |
| `importar_conexiones` | sin atajo | Traer las conexiones de PuTTY o MobaXterm |
| `renombrar_pestana` | `ctrl+shift+r` | Cambiar el nombre de la pestaña |
| `separar_pestana` | `ctrl+shift+n` | Mover la pestaña a una ventana nueva |
| `siguiente_agente` | `ctrl+shift+a` | Ir al agente que terminó o pide permiso |
| `prompt_anterior` | `ctrl+alt+arriba` | Ir al comando anterior |
| `prompt_siguiente` | `ctrl+alt+abajo` | Ir al comando siguiente |
| `copiar_salida` | `ctrl+shift+o` | Copiar la salida del último comando |
| `plegar_salida` | `ctrl+shift+j` | Plegar la salida del último comando |
| `zoom_mas` | `ctrl+mas` | Agrandar la letra |
| `zoom_mas_alterno` | `ctrl+igual` | Agrandar la letra (alternativo) |
| `zoom_menos` | `ctrl+menos` | Achicar la letra |
| `zoom_reiniciar` | `ctrl+0` | Tamaño de letra normal |
| `perfil_1` | `ctrl+shift+1` | Nueva pestaña con el perfil 1 |
| `perfil_2` | `ctrl+shift+2` | Nueva pestaña con el perfil 2 |
| `perfil_3` | `ctrl+shift+3` | Nueva pestaña con el perfil 3 |
| `perfil_4` | `ctrl+shift+4` | Nueva pestaña con el perfil 4 |
| `perfil_5` | `ctrl+shift+5` | Nueva pestaña con el perfil 5 |
| `perfil_6` | `ctrl+shift+6` | Nueva pestaña con el perfil 6 |
| `perfil_7` | `ctrl+shift+7` | Nueva pestaña con el perfil 7 |
| `perfil_8` | `ctrl+shift+8` | Nueva pestaña con el perfil 8 |
| `perfil_9` | `ctrl+shift+9` | Nueva pestaña con el perfil 9 |

En el visor de archivos, <kbd>Ctrl</kbd>+<kbd>F</kbd> busca, <kbd>Ctrl</kbd>+<kbd>E</kbd> edita, <kbd>Ctrl</kbd>+<kbd>S</kbd> guarda, <kbd>Alt</kbd>+<kbd>Z</kbd> ajusta las líneas y <kbd>Esc</kbd> sale. No se cambian.
