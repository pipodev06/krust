# Emulador de terminal en Rust: especificaciones

Estado: borrador v0.1 (2026-12-10). Nombre del proyecto: **krust**.

## 1. Decisiones fijadas

| Tema | Decisión |
|---|---|
| Tipo | Emulador de terminal con ventana propia (ejecuta un shell existente vía PTY) |
| Interfaz | egui/eframe (Rust puro, dibuja con GPU) |
| Plataformas | Windows primero; macOS y Linux después |
| Meta | Uso personal primero; publicación abierta al terminar |
| Parser | Crate `vte` con grilla propia |
| PTY | Crate `portable-pty` (ConPTY en Windows, PTY Unix en el resto) |
| Shell por defecto (Windows) | PowerShell 7 si está instalado; si no, `cmd` |
| Licencia | MIT |
| Versionado | SemVer, tags `vX.Y.Z`; mientras sea `0.x`, los cambios incompatibles suben MENOR |

## 2. Alcance

**Entra en la v0.1 (fases 0 a 6)**
- Ventana con grilla de texto monoespaciado.
- Shell real conectado por PTY: entrada y salida.
- Colores ANSI de 16, 256 y truecolor; negrita, subrayado e inverso.
- Movimiento de cursor, borrado, scroll y scrollback.
- Redimensionado de ventana que avisa al PTY.
- Teclado completo, selección con ratón, copiar y pegar.
- Pantalla alterna (`vim`, `less`, `htop`), pegado entre corchetes, reporte de ratón.
- Unicode con caracteres anchos (CJK, emoji).

**Después de la v0.1 (fases 7 a 9)**
- Configuración TOML, temas y fuentes.
- Pestañas y paneles divididos.
- Instalador, CI y publicación.

**No-objetivos**
- Shell propio ni lenguaje de scripting.
- Ligaduras tipográficas en la v0.1.
- Protocolos de imágenes (sixel, kitty) en la v0.1.
- Multiplexor tipo tmux.

## 3. Arquitectura

Capas independientes, cada una un módulo:

```
PTY (hilo lector) --bytes--> Parser (vte) --eventos--> Grilla --> Render (egui)
                                                          ^
Entrada (teclado/ratón) --bytes--> PTY (escritura) -------+ (redimensionado)
```

- **pty**: lanza el shell, lee en un hilo aparte y envía los bytes por canal; escribe la entrada y redimensiona.
- **terminal**: parser `vte` que traduce secuencias de escape a operaciones sobre la grilla; la grilla guarda celdas (carácter, colores, atributos), cursor, scrollback y modos.
- **interfaz**: dibuja la grilla con egui, traduce teclas y ratón a bytes, gestiona selección y portapapeles.
- **configuracion**: lectura del TOML (fase 7).

La grilla es el único estado compartido; se protege con un bloqueo breve o se pasa por mensajes, a decidir en la fase 2.

## 4. Estructura de carpetas

```
src/
  main.rs
  pty/
  terminal/      (parser y grilla)
  interfaz/
  configuracion/
docs/
ESPECIFICACIONES.md
```

## 5. Compatibilidad objetivo

- `TERM=xterm-256color`.
- Secuencias CSI (cursor, borrado, SGR, scroll), OSC (título de ventana), modos DEC (pantalla alterna, cursor visible, pegado entre corchetes, ratón).
- Verificación manual con `vim`, `less`, `htop`, `git log`, y la suite `vttest`.

## 6. Rendimiento (metas medibles)

- Latencia tecla a pantalla: menos de 20 ms en uso normal.
- Volcado de un archivo grande con `cat`: sin congelar la ventana; el render se limita a la tasa de refresco y no a cada lectura.
- Memoria del scrollback acotada (por defecto 10 000 líneas).

## 7. Pruebas

Solo para lógica crítica: el parser y la grilla (secuencias de escape a estado esperado), con `cargo test`. La interfaz se verifica a mano.

## 8. Fases

| Fase | Resultado verificable |
|---|---|
| 0 | Repo, este documento, nombre y licencia |
| 1 | Ventana egui que dibuja una grilla monoespaciada |
| 2 | PTY: lanza PowerShell, lee y escribe |
| 3 | Parser: texto, cursor, borrado y colores SGR |
| 4 | Grilla con scrollback y redimensionado que avisa al PTY |
| 5 | Teclado completo, selección con ratón, copiar y pegar |
| 6 | Compatibilidad: `vim`, `less`, `htop` y `vttest` funcionan |
| 7 | Configuración TOML, temas y fuentes |
| 8 | Pestañas y paneles divididos |
| 9 | Publicación: v0.1.0, licencia y CI (el instalador pasó a la fase 10) |
| 10 | Uso diario: instalador, abrir en una carpeta y recuperar la sesión |
| 11 | Proyectos: abrir un proyecto con sus paneles y comandos ya listos |
| 12 | Centro de agentes: notificaciones de Claude Code, ir a la sesión que espera, sesión por `git worktree` |
| 13 | Bloques de comandos: duración, plegar la salida, repetir, historial por proyecto |

## 9. Diseño aprobado

Maqueta HTML aprobada el 2026-12-10 (ventana principal oscura y clara, paneles divididos, configuración y logos). Sigue el sistema de diseño del usuario; los colores viven solo en `src/interfaz/tema.rs`. Logo elegido: opción 1, hexágono con `>_` (la más legible a 16 px).

## 10. Estado

- [x] Fase 0: repositorio, licencia MIT y esqueleto.
- [x] Fase 1: ventana egui con tema claro y oscuro y grilla de ejemplo monoespaciada.
- [x] Fase 2: PTY. El shell corre en un hilo lector y entrega bytes por un canal; la grilla la modifica solo el hilo de la interfaz (sin bloqueos compartidos). El intérprete `provisional.rs` se reemplaza en la fase 3.
- [x] Fase 3: parser `vte` en `src/terminal/parser.rs` (texto, cursor, borrado, inserción, SGR de 16, 256 y truecolor, atributos). Reemplaza al intérprete provisional.
- [x] Fase 4: historial (10 000 líneas), rueda del ratón y Mayús+RePág/AvPág, barra de posición y redimensionado que conserva el contenido (al achicar sube al historial; al agrandar se recupera). El ancho recorta o rellena: no hay reflujo de líneas largas.
- [x] Fase 5: selección con ratón (arrastrar, doble clic palabra, triple clic línea), copiar (Ctrl+C con selección o Ctrl+Mayús+C), pegar (Ctrl+V o Ctrl+Mayús+V) con pegado entre corchetes, teclas F1-F12 y modificadores (Ctrl, Alt, Mayús) y modo de flechas de aplicación. Sin pegar con clic derecho todavía.
- [x] Fase 6: compatibilidad (pantalla alterna, regiones de desplazamiento, reporte de ratón SGR/clásico, Unicode ancho, dibujo de líneas, título OSC, borrado con fondo).
- [x] Fase 7: configuración TOML (`config.toml` en la carpeta de configuración del sistema): tema, tamaño y archivo de fuente, shell e historial.
- [x] Fase 8: pestañas y paneles divididos (árbol de divisiones, barras arrastrables, foco por clic y por dirección). Atajos: Ctrl+Mayús+Intro nueva pestaña, +D dividir a la derecha, +E dividir abajo, +W cerrar panel, Ctrl+Tab y Ctrl+Mayús+Tab cambiar de pestaña, Alt+Mayús+flechas mover el foco.
- [x] Revisión posterior: renderizador glow, ajustes en la app, barra de título propia, zoom con Ctrl+rueda, carpeta actual por OSC 7 / 9;9. La fase 9 (versión, CI, instalador, logo) queda en pausa hasta nueva revisión.
- [x] Personalización: esquemas de colores (dracula, nord, gruvbox, tokyo-night, solarized) y colores propios, cursor (forma y parpadeo), márgenes, interlineado y perfiles de shell con menú junto al «+» (Ctrl+Mayús+1..9).
- [x] Atajos editables (`[atajos]` en config.toml), reordenar pestañas (arrastrar o Ctrl+Mayús+RePág/AvPág), Ctrl+Retroceso borra palabra, ancho de pestañas dinámico o fijo.
- [x] Mayús+Intro inserta salto de línea (ESC CR) y aviso de actividad por pestaña (punto gris trabajando, verde en silencio tras 3 s, ámbar con campana; parpadeo en la barra de tareas si la ventana no está activa).
- [x] Enlaces: Ctrl+clic abre URLs y rutas existentes (`archivo:línea:col`) en el editor de `editor` o el programa del sistema; subrayado al mantener Ctrl.
- [x] Perfiles SSH: hosts de ~/.ssh/config en el menú de perfiles, reconexión con Intro si la conexión cae, franja de color por perfil y nombre del host en la pestaña.
- [x] Iconos Phosphor (`egui-phosphor`) en la barra de pestañas, el menú de perfiles y Ajustes, con tooltips.
- [x] Confirmación al cerrar ventana, pestaña o panel con algo en uso (opción `confirmar_cierre`).
- [x] Búsqueda en el historial (Ctrl+Mayús+F): resaltado, contador, Intro/Mayús+Intro, distinguir mayúsculas.
- [x] Ajustes como pestaña con secciones (Apariencia, Terminal, Comportamiento, Perfiles, Atajos, Avanzado), con guardado automático, vista previa y avisos junto a cada campo. El selector de fuentes ofrece las monoespaciadas del sistema y las de la carpeta `fuentes` de la configuración, adonde se copian las que se añaden. Los atajos se graban pulsando las teclas. La guía de Starship da las órdenes del sistema y shell en uso e indica qué pasos ya están hechos. Con la pestaña abierta, los cambios hechos en `config.toml` con otro programa se aplican solos.
- [x] Reajuste de líneas al cambiar el ancho (reflujo): las filas partidas por ancho se marcan y se recomponen; opción `reflujo_lineas`.
- [x] Optimización: el redibujo se limita a ~30 cuadros/s durante ráfagas de salida (CPU bajo carga de 34 % a 12 % de un núcleo; reposo 0 %).
- [x] Panel lateral (Ctrl+Mayús+B): sesiones de todas las pestañas con estado (trabajando, listo, aviso), detección de Claude Code y de preguntas de permiso, y archivos mencionados en la salida del panel con foco.
- [x] Vista «Perfiles» del panel lateral: abre pestañas con un clic o con doble clic (`abrir_perfiles`), con sus opciones en el clic derecho, y muestra si cada servidor SSH responde (conexión TCP cada 30 s).
- [x] Copiar, enlaces y archivos del panel lateral unen las filas partidas por el ancho; la confirmación al cerrar detecta programas en marcha dentro del shell (claude, node, etc.) y los nombra.
- [x] Colores propios en Ajustes (fondo, texto, acento y 16 ANSI) y clic derecho que copia la selección o pega.
- [x] Los perfiles SSH automáticos siguen las líneas `Include` de `~/.ssh/config` (comodines `*` y `?` en el nombre del archivo, hasta 5 niveles).
- [x] Paleta de comandos (Ctrl+Mayús+P) con filtro sin tildes y renombrar pestañas (doble clic o Ctrl+Mayús+R; vacío vuelve al título automático).
- [x] Marcas de prompt (OSC 133): PowerShell y cmd las emiten; barrita en el margen (verde/roja/gris según el código de salida), saltar entre prompts (Ctrl+Alt+↑/↓) y copiar la salida del último comando (Ctrl+Mayús+O).
- [x] Bloques de comandos: la fila del comando muestra cuánto tardó (desde 1 s; al acercar el puntero, siempre) y botones para plegar la salida (Ctrl+Mayús+J), copiarla o escribir otra vez el comando. Repetir no pulsa Intro: el texto sale de la pantalla y un programa pudo falsearlo. PowerShell anuncia el inicio de la ejecución; cmd no puede, así que no muestra duración.
- [x] Hipervínculos OSC 8 (Ctrl+clic; solo http, https, mailto y file) y OSC 52 de escritura al portapapeles (opción `permitir_osc52`; nunca responde a la lectura).
- [x] Vista «Git» del panel lateral (solo lectura): rama, adelante/atrás, archivos cambiados y últimos commits de la carpeta del panel con foco.
- [x] Zoom de panel (Ctrl+Mayús+Z): el panel enfocado ocupa toda la pestaña; los demás siguen vivos. Se restaura al repetirlo, al mover el foco, dividir o cerrar.
- [x] Fase 10: sin ventana de consola en release y `errores.log` con los cierres inesperados; `krust <carpeta>`, `--perfil` y `--version`; pestañas y paneles heredan la carpeta (nunca rutas de red anunciadas por la salida); sesión en `sesion.toml` (la gestiona una sola ventana, SSH espera a Intro, opción `restaurar_sesion`); instalador por usuario con Inno Setup (`instalador/crear.py`). Límites: Git Bash y WSL no anuncian su carpeta; en Windows 11 el menú sale en «Mostrar más opciones»; sin firma digital.
- [x] Seguridad: las rutas de red (`\\equipo\...`) que salen de la terminal no se comprueban ni se abren en enlaces, panel lateral, vista Git ni carpetas heredadas; en Windows bastaría consultarlas para enviar las credenciales del usuario. También se descartan las rutas locales que pasan por un enlace simbólico hacia la red. Las unidades de red con letra sí funcionan.
- [x] Seguridad: la vista Git pide aprobar cada repositorio una vez (`repositorios-de-confianza.txt`, junto a `config.toml`), porque su configuración puede ejecutar programas; Ctrl+clic abre solo tipos de archivo conocidos y muestra los demás en el Explorador; OSC 52 copia solo desde el panel con foco y lo avisa en la barra de estado.
- [x] Robustez: una configuración con errores se copia a `config-danada.toml` antes de guardar encima; un perfil que falla al abrirse deja el error a la vista y espera Intro; la salida continua no congela la ventana ni llena la memoria.
- [x] Ventanas separadas: una pestaña soltada lejos de la barra, o con Ctrl+Mayús+N, pasa a una ventana nueva con su shell vivo; soltada sobre la barra de otra ventana, se une a ella. Al cerrar la principal, otra ocupa su lugar. La sesión reúne las pestañas de todas, y al cerrarlas seguidas (30 s) también las recién cerradas. La pestaña de Ajustes no se separa.
- [x] Panel lateral con tarjetas: cada sesión muestra título, estado, rama (leída de `.git/HEAD`, sin ejecutar git) y tiempo en silencio. Los botones de las vistas quedan siempre en una fila.
- [x] Vista Git con árbol de commits de todas las ramas (80 más recientes), etiquetas de ramas y tags, detalle de cada commit y diferencias por archivo, también de los cambios pendientes. Las diferencias nunca ejecutan los programas externos que configure el repositorio.
- [x] Agentes de IA: se reconocen por los procesos de cada shell (Claude, Codex, OpenCode, Gemini, Copilot, Cursor, Aider, Goose y Amp); por SSH, WSL o Docker, por el título o la pantalla. Solo se consulta mientras hay actividad.
- [x] Vista «Agentes»: los de todas las ventanas, primero los que piden permiso o terminaron; Ctrl+Mayús+A (o clic en la barra de estado) va al siguiente que espera.
- [x] Revisión de cambios: archivos del repositorio que cambiaron desde que empezó el agente, con commit o sin él y sin contar lo que ya estaba modificado. «Marcar como revisado» empieza de nuevo. Solo en repositorios aprobados.
- [x] Avisos del sistema cuando un agente termina o pide permiso y Krust está detrás (opción `avisos`), y cuando un programa lo pide con OSC 9 u OSC 777. En Windows, el clic lleva al panel; en macOS y Linux usan `osascript` y `notify-send`.
- [x] Starship se enciende o se apaga solo en Krust (`usar_starship`, para PowerShell), lo active o no el perfil del usuario. La barrita del margen se alinea con la línea del comando aunque el prompt ocupe varias.
- [x] Con la ventana minimizada o tapada se siguen leyendo los shells y avisando de los agentes.
- [x] Actualizaciones: una vez al día se consulta la última release del repositorio con el `curl` del sistema (opción `buscar_actualizaciones`); el aviso sale en la barra de estado. El instalador se descarga y ejecuta solo si el usuario lo pide y si su firma (minisign) es de Krust y de esa versión. Falta crear la llave: sin ella solo se abre la página de la versión. Lo descargado se conserva y se comprueba de nuevo al abrir Krust. «Actualizar» descarga y reinicia sin preguntar más; si hay algo en marcha, muestra qué se detendrá y espera.
- [x] CI en GitHub Actions: cada cambio en `main` pasa formato, clippy y pruebas en Windows y Linux; una etiqueta `vX.Y.Z` genera el instalador como artefacto. Ningún flujo publica releases.
- [x] Compatibilidad: salto de línea pendiente en la última columna, `CSI b` (repetir), `CSI Z` (tabulador atrás) y SGR 58 (se ignora sin alterar otros atributos).
- [x] Ctrl+C detiene los programas aunque Krust se abra desde uno que lo ignora (Windows hereda esa orden de padres a hijos).
- [x] Pegar imágenes: se guardan en PNG en la carpeta temporal (`krust`, se borran a los 7 días) y se pega la ruta, que Claude Code convierte en imagen adjunta. Con Ctrl+Mayús+V o clic derecho también se pegan las rutas de archivos copiados. En SSH no se pega y se avisa.
- [x] Sin parpadeo al redimensionar: el programa recibe el tamaño nuevo solo cuando deja de cambiar, y tras un borrado de pantalla se esperan hasta 8 ms el contenido antes de dibujar.
- [x] Optimización: la salida de un panel que no se ve pide como mucho 4 cuadros por segundo (de 20 % a 3 % de un núcleo con un agente trabajando en otra pestaña), salvo que su programa esté detenido esperando a la terminal; la de un panel visible pide un cuadro por trozo y no dos.

Requisito descubierto: ConPTY consulta la posición del cursor (`ESC[6n`) y no continúa hasta recibir `ESC[fila;colR`. El parser de la fase 3 debe seguir respondiendo esa consulta. Además, en Windows la lectura del PTY no termina al salir el shell: el fin se detecta esperando al proceso hijo.

## 11. Pendientes

- [x] Nombre del proyecto: krust.
- [x] Licencia: MIT.
- [x] Fuente monoespaciada incluida por defecto: JetBrains Mono (Nerd Fonts, OFL).
- [ ] Firma digital del ejecutable y el instalador, antes de publicarlo.
- [x] Compartir la grilla entre hilos: no se comparte; el PTY envía bytes por un canal.
- [x] Visor (opción `visor`): Ctrl+clic en una ruta abre el texto (hasta 5 MB, con números y salto a la línea) o la imagen (PNG, JPG, WebP, BMP y el primer cuadro de un GIF, con zoom y arrastre) en un panel al lado; un botón la abre en el editor. No se guarda en la sesión. Soltar archivos sobre una terminal escribe sus rutas.
- [x] Perfiles telnet y serie (`conexion`, `destino`, `puerto`, `velocidad`): se reconectan con Intro y no se conectan solos al recuperar la sesión. Telnet propio, sin dependencias (eco, tamaño y tipo de terminal), con aviso permanente de que no cifra. Serie con `serialport`, siempre 8N1 y sin control de flujo; sin probar todavía con un equipo real.
- [x] Proyectos (`proyectos.toml`, junto a `config.toml`): una pestaña guardada con sus divisiones, carpetas y un comando opcional por panel, que solo escribe el usuario. Se abren desde el menú «▾» o la paleta. El comando espera al prompt y no se ejecuta en conexiones ni si falta la carpeta o el perfil.
- [x] Pegado revisado (opción `revisar_pegado`): pregunta antes de pegar un comando que descarga y ejecuta, va codificado (lo muestra decodificado), borra un disco o la carpeta personal, quita protecciones, abusa de herramientas de Windows, oculta su ventana o lleva texto invisible. No se revisa lo que se pega a un agente o a un programa de pantalla completa. Todo se analiza en el equipo.
- [x] Vigilancia de procesos (opción `vigilar_procesos`): cada 2 s, en los paneles con actividad, revisa los programas nuevos y muestra un aviso del sistema si uno descarga y ejecuta, borra de más, quita protecciones, abusa de herramientas de Windows, va codificado y oculto, o corre suelto en la carpeta temporal. No los detiene, y uno que dure menos de 2 s puede no verse.
- [x] `TERM_PROGRAM=krust` y, con `avisos` activo, `KRUST_AVISA=1`: los hooks de los agentes pueden callar para no repetir el aviso.
- [x] Prompt propio (sección «Prompt» de Ajustes): estilo, líneas, símbolo y datos con su orden y color, con vista previa. Se guarda en `[prompt]` de `config.toml` y genera `prompt.toml`, que los terminales de Krust reciben en `STARSHIP_CONFIG`; el `starship.toml` del usuario no se toca. En PowerShell, el primer prompt y el que sigue a `clear` van sin línea en blanco inicial.
- [x] Avisos: también al terminar un comando de más de `aviso_de_comando` segundos (30; 0 lo apaga), botón «Probar notificación» y campana en la barra superior con los últimos 50 (en memoria; los de riesgo son los últimos en salir). Cada uno se despliega con su texto, y los de riesgo dicen el comando, el PID y si el proceso sigue en marcha. Su pestaña lleva una campanita hasta que se entra en ella, y los de riesgo dejan una franja sobre la terminal hasta descartarla. Un aviso pedido con el panel a la vista no cuenta como repetido.
- [x] En Windows, si Krust hereda el bloqueo de enlaces simbólicos del instalador 0.1.0, se reabre solo desde el Explorador. No lo hace si se abrió con una carpeta o un perfil.
- [x] Diálogos propios (`dialogo.rs`): la confirmación de cierre y la del pegado pertenecen a su pestaña y no impiden pasar a otra. `cerrar_sin_preguntar` lista los programas que no la piden.
- [x] Pestañas: menú con clic derecho (renombrar, duplicar, mover, cerrar), el nombre se escribe en la propia pestaña y Ctrl+Mayús+T reabre las últimas 10 cerradas en la ventana, sin sus programas.
- [x] Monitor (Ctrl+Mayús+M o el pulso de la barra superior): CPU y memoria de todo el equipo o solo de lo que corre en Krust, por terminal. Se mide cada 2 s y únicamente con su pestaña a la vista. Busca por nombre o por el inicio del PID. «Detener» pide confirmación y rechaza los procesos del sistema y el propio Krust; si Windows niega el permiso, ofrece «Detener como administrador», que lo pide solo para ese proceso. Dos indicadores muestran el procesador y la memoria del equipo con zonas de color y el estado escrito, y lo que gasta Krust; su diseño se elige entre tacómetro, luces y número (`indicadores`).
- [x] Explorador en «Archivos» del panel lateral, en lugar de la lista de rutas de la salida (que se siguen abriendo con Ctrl+clic): árbol de la carpeta de la terminal con foco. Solo mira: abre en el visor, copia la ruta o abre una terminal ahí.
- [x] Diferencias: «Ajustar líneas» (Alt+Z) parte el texto largo. «Ver archivo» lo abre en Krust y «Abrir con», en un editor instalado (Zed, VS Code, Cursor…), en la línea del primer cambio. Si Windows no avisa de que se soltó el botón del ratón, Krust lo comprueba y termina el arrastre.
- [x] Pestaña «Avisos», desde la campana o la paleta de comandos: la lista y, al lado, el detalle del elegido. Con un panel ampliado, los avisos de los ocultos también se anotan.
- [x] Servidores SSH propios (vista «Perfiles», «Agregar conexión»): se guardan en `[[servidores]]` de `config.toml` con destino, puerto, llave y color. Krust crea `~/.ssh/krust_ed25519` y la instala en el servidor (Linux y macOS); las contraseñas y claves las piden `ssh` y `ssh-keygen` en su terminal y nunca se guardan. Menú: editar, duplicar, probar acceso, instalar la llave, cambiar su clave y quitar.
- [x] Una pestaña nueva empieza en la carpeta personal, salvo que su perfil fije otra; con `misma_carpeta = true`, en la de la pestaña actual. Dividir y duplicar conservan la carpeta.
- [x] El explorador no consulta el destino de los enlaces que llevan a otro equipo: en Windows bastaría para enviar las credenciales del usuario.
- [x] Perfiles en dos grupos: los del equipo se detectan siempre y se pueden ocultar (`perfiles_ocultos`) o cambiar (uno en `[[perfiles]]` con el mismo nombre lo reemplaza), y los propios van aparte. Una configuración anterior, sin `perfiles_ocultos`, ofrece los mismos perfiles que antes.
- [x] «Deshacer» en Ajustes vuelve atrás cambio por cambio, y sigue disponible al cerrar y abrir la pestaña mientras nada más cambie la configuración.
- [x] «Agregar conexión» en el panel lateral reúne SSH, telnet y puerto serie. En telnet, Retroceso envía Ctrl+H (`retroceso_ctrl_h`).
- [x] Explorador: ruta clicable, doble clic para entrar y «Ir aquí en esta terminal», que solo escribe la orden con PowerShell o cmd y el prompt vacío: a un agente u otro programa le llegaría como texto.
- [x] Interfaz a gusto: botones con ícono y texto, solo ícono o solo texto (`botones`), tres tamaños (`tamano_interfaz`) y ocho colores de acento, que se ajustan hasta leerse bien en cada tema. Ctrl+Mayús+L lleva el teclado al panel lateral: flechas, Intro, y la tecla Menú o Mayús+F10 para las opciones.
- [x] Al quitar un perfil o servidor con sesiones abiertas, se puede elegir cerrarlas también, en todas las ventanas. Un perfil propio que abre `ssh` se convierte en servidor y antes se muestra lo que no se conserva.
- [x] Instalar una llave dice cuál es, no la repite si ya estaba y le pone el comentario `krust:<llave>@<equipo>`, para reconocerla en el servidor.
- [x] Explorador, en Windows: «Este equipo» con los discos y su espacio libre (de los de red y extraíbles solo la letra, sin consultarlos). Los archivos ocultos del sistema se muestran solo si se pide.
- [x] El editor se elige de una lista de los instalados; «Otro…» deja escribir el comando.
- [x] Las pestañas Ajustes, Monitor y Avisos llevan su propio color, para distinguirlas de las terminales. Se cambia o se quita en Ajustes, Apariencia (`[colores_pestanas]`), y el título se ajusta hasta leerse bien en cada tema.
