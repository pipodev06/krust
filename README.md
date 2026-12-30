<div align="center">

<p>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="imagenes/banner-oscuro.svg">
  <img src="imagenes/banner.svg" alt="Krust: emulador de terminal para Windows con pestañas, paneles divididos y vista Git" width="100%">
</picture>
</p>

![Rust 2024](https://img.shields.io/badge/Rust-2024-4F7F78?style=flat-square&labelColor=2D3235)
![egui 0.38](https://img.shields.io/badge/egui-0.38-4F7F78?style=flat-square&labelColor=2D3235)

[Descargas](#descargas) · [Funciones](#funciones) · [Cómo funciona](#cómo-funciona) · [Instalación](#instalación) · [Uso](#uso) · [Configuración](#configuración) · [Seguridad](#seguridad) · [Participa](#participa)

</div>

![Krust con tres paneles divididos y el panel lateral con las sesiones](imagenes/portada.png)

## Descargas

Descárgalo de la [última versión](https://github.com/pipodev06/krust/releases/latest) o [compílalo desde el código](#compilar-desde-el-código).

| Archivo | Para qué | Estado |
|---|---|---|
| `krust-<versión>-instalador.exe` | Instalador para Windows 10/11, solo para tu usuario. | Disponible |
| `krust-<versión>-instalador.exe.minisig` | Firma del instalador. Krust la comprueba al actualizarse. | Disponible |

## Funciones

| Sesiones | Panel lateral |
|---|---|
| **Pestañas y paneles divididos** · **escribir en todos los paneles** a la vez · mover una pestaña a otra ventana · **proyectos** que abren sus carpetas y comandos · **guardar la salida** de una terminal en un archivo · recuperar la sesión al abrir · perfiles de shell (PowerShell, cmd, Git Bash, WSL) | **Qué hace cada sesión** (trabajando, lista, aviso) · aviso cuando un agente de IA termina o pide permiso, o al acabar un comando largo · **historial de avisos** · **monitor** de CPU, memoria y **puertos** del equipo · explorador de archivos · **visor** de Markdown, código e imágenes, que también edita |
| **Git y SSH** | **Herramientas** |
| **Vista Git** de solo lectura: rama, cambios, árbol de commits y diferencias · **servidores SSH** propios o de `~/.ssh/config`, en grupos y con aviso si responden · **túneles** y servidor de salto · **gestor de llaves SSH**: crear, instalar, exportar y quitar · pegar una imagen o soltar un archivo en una terminal SSH lo **envía al servidor** y escribe su ruta · **archivos del servidor** en el panel lateral: ver, editar, descargar y subir · **importar** las conexiones de PuTTY y MobaXterm · telnet, con usuario y contraseña si hacen falta, y puerto serie | **Buscador general** · **comandos guardados** con nombre · **resaltar** errores, avisos, direcciones IP y tus palabras · búsqueda en el historial · resultado y duración de cada comando, con su salida plegable · enlaces con Ctrl+clic · **editor del prompt** (Starship) · temas (Dracula, Nord, Gruvbox, Tokyo Night, Solarized) |

<details>
<summary>Ajustes</summary>

![Ajustes de Krust, sección Apariencia, con la vista previa del tema](imagenes/ajustes.png)

</details>

## Cómo funciona

<p>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="imagenes/flujo-oscuro.svg">
  <img src="imagenes/flujo.svg" alt="La ventana envía las teclas al shell por el PTY; la salida pasa por el parser a la grilla y vuelve a la ventana" width="100%">
</picture>
</p>

| Pieza | Qué hace |
|---|---|
| **Ventana** | Dibuja pestañas, paneles, panel lateral y ajustes con egui. |
| **PTY** | Abre el shell de cada panel y le pasa lo que escribes. |
| **Parser** | Interpreta la salida (colores, cursor, pantalla alterna, OSC) y la guarda en la grilla, con hasta 10 000 líneas de historial. |

## Requisitos

- Windows 10 (versión 1809) o superior, de 64 bits.
- Recomendado: [PowerShell 7](https://learn.microsoft.com/powershell/scripting/install/installing-powershell-on-windows). Sin él, Krust usa Windows PowerShell.

## Instalación

1. Ejecuta `krust-<versión>-instalador.exe`. Se instala solo para tu usuario, sin permisos de administrador.
2. Si Windows SmartScreen lo advierte, compara el SHA-256 del archivo con el que GitHub muestra junto al instalador en la versión.

```powershell
winget install Microsoft.PowerShell            # opcional, recomendado
Get-FileHash .\krust-<versión>-instalador.exe  # SHA-256 para comparar
```

Al desinstalar se conserva tu configuración.

## Uso

```text
krust                       recupera la sesión anterior
krust .                     abre una ventana en la carpeta actual
krust D:\proyectos          abre una ventana en esa carpeta
krust --perfil "Git Bash"   usa ese perfil (también -p)
krust --version             muestra la versión
```

En el Explorador: clic derecho en una carpeta, «Mostrar más opciones», «Abrir en Krust».

| Atajo | Acción |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>Mayús</kbd>+<kbd>P</kbd> | Buscador general: comandos, ajustes, pestañas y servidores |
| <kbd>Ctrl</kbd>+<kbd>Mayús</kbd>+<kbd>B</kbd> | Panel lateral |
| <kbd>Ctrl</kbd>+<kbd>Mayús</kbd>+<kbd>M</kbd> | Monitor de CPU, memoria y puertos |
| <kbd>Ctrl</kbd>+<kbd>Mayús</kbd>+<kbd>L</kbd> | Usar el teclado en el panel lateral |
| <kbd>Ctrl</kbd>+<kbd>Mayús</kbd>+<kbd>Intro</kbd> / <kbd>W</kbd> | Nueva pestaña / cerrar panel |
| <kbd>Ctrl</kbd>+<kbd>Mayús</kbd>+<kbd>T</kbd> | Reabrir la última pestaña cerrada |
| <kbd>Ctrl</kbd>+<kbd>Mayús</kbd>+<kbd>D</kbd> / <kbd>E</kbd> | Dividir a la derecha / abajo |
| <kbd>Ctrl</kbd>+<kbd>Mayús</kbd>+<kbd>X</kbd> | Escribir en todos los paneles de la pestaña a la vez |
| <kbd>Ctrl</kbd>+<kbd>Mayús</kbd>+<kbd>N</kbd> | Mover la pestaña a una ventana nueva |
| <kbd>Ctrl</kbd>+<kbd>Mayús</kbd>+<kbd>A</kbd> | Ir al agente de IA que terminó o pide permiso |
| <kbd>Ctrl</kbd>+<kbd>Mayús</kbd>+<kbd>F</kbd> | Buscar en el historial |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Ajustes |

Todos los atajos se cambian en Ajustes, sección Atajos. La lista completa está en la [guía de configuración](CONFIGURACION.md#atajos).

## Configuración

Cada opción, con su valor por defecto, está en la [guía de configuración](CONFIGURACION.md). Todo vive en `%APPDATA%\krust`. Ajustes guarda solo, y con Ajustes abierto, lo que cambies en `config.toml` con otro programa se aplica al momento.

| Archivo | Para qué |
|---|---|
| `config.toml` | Tema, fuente, shell, perfiles, atajos y opciones. |
| `prompt.toml` | El prompt que eliges en Ajustes, para Starship. Lo escribe Krust; tu `starship.toml` no se toca. |
| `ssh.toml` | Con qué llave se entró a cada servidor y cuándo. No guarda contraseñas ni llaves. |
| `sesion.toml` | Pestañas, paneles y carpetas para recuperar la sesión. No guarda la salida ni los comandos. Se apaga con `restaurar_sesion = false`. |
| `proyectos.toml` | Pestañas que guardas como proyecto, con el comando que escribas para cada panel. Va sin cifrar: no pongas contraseñas. |
| `comandos.toml` | Tus comandos guardados. Va sin cifrar: no pongas contraseñas. |
| `fuentes` | Fuentes que añades en Ajustes. |
| `repositorios-de-confianza.txt` | Repos que aprobaste para la vista Git. |
| `errores.log` | Cierres inesperados. |

> [!NOTE]
> `errores.log` puede incluir fragmentos de lo que había en pantalla. Revísalo antes de compartirlo.

## Seguridad

- **Actualizaciones firmadas:** Krust busca una versión nueva una vez al día (se apaga en Ajustes, Avanzado), no descarga nada sin que lo pidas y solo instala lo firmado con su llave.
- **Vista Git:** pide aprobar cada repositorio una vez, porque la configuración de un repo puede ejecutar programas. Las diferencias nunca ejecutan herramientas externas.
- **Rutas de red:** las rutas `\\equipo\...` que aparecen en la salida no se abren ni se comprueban, para no enviar tus credenciales de Windows.
- **Enlaces:** Ctrl+clic abre direcciones web y solo tipos de archivo conocidos; los demás se muestran en el Explorador.
- **Pegado revisado:** Krust pregunta antes de pegar comandos con trucos conocidos (descargar y ejecutar, codificados, borrado masivo). No reemplaza a un antivirus.
- **Procesos vigilados:** si en una terminal se lanza un programa que parece peligroso, avisa con una notificación. No lo detiene.
- **Contraseñas de telnet:** si eliges guardarlas, las cifra Windows con tu cuenta, en su Administrador de credenciales. Krust las envía una sola vez, cuando el equipo las pide. Telnet no cifra: en la red viajan a la vista.
- **Salida en un archivo:** se guarda solo si lo pides, por terminal y con un aviso a la vista. El archivo va sin cifrar y puede incluir lo que se vio en pantalla.
- **Importar conexiones:** de PuTTY y MobaXterm se leen las sesiones, nunca sus contraseñas. Los comandos que ejecutaban al entrar no se traen.
- **Administrador:** Krust abre una ventana aparte, marcada, después del aviso de Windows. Nunca mezcla en una misma ventana terminales con y sin permisos.
- **Portapapeles (OSC 52):** un programa puede escribir en él solo desde el panel con foco, con aviso; nunca leerlo.

## Compilar desde el código

Requisitos: Rust estable y, para el instalador, [Inno Setup 6](https://jrsoftware.org/isinfo.php) y Python 3.

```powershell
cargo run
cargo test
cargo clippy --all-targets
python instalador/crear.py      # genera instalador/salida/krust-<versión>-instalador.exe
```

Para publicar una versión:

1. Sube el número en `Cargo.toml` y la etiqueta `vX.Y.Z`. GitHub Actions prueba y genera el instalador, sin publicarlo.
2. Ejecuta `python instalador/publicar.py X.Y.Z`: firma el instalador en tu equipo y crea la versión en GitHub con el `.exe` y su `.minisig`.

> [!WARNING]
> La primera vez crea la llave con `cargo install rsign2` y `rsign generate -p ~/.krust/krust.key.pub -s ~/.krust/krust.key`, y copia la última línea de `krust.key.pub` a `instalador/llave-publica.txt`. Guarda una copia de la llave privada fuera del repositorio: sin ella, los Krust instalados no aceptarán más actualizaciones.

## Estructura

```text
src/
├── main.rs              # arranque, sesión y ventanas
├── argumentos.rs        # krust [carpeta] [--perfil]
├── actualizaciones.rs   # búsqueda y comprobación de versiones firmadas
├── sesion.rs            # sesion.toml
├── registro.rs          # errores.log
├── configuracion/       # config.toml y perfiles SSH
├── interfaz/            # pestañas, paneles, panel lateral, Git, ajustes y atajos
├── pty/                 # shell de cada panel
└── terminal/            # parser vte y grilla
instalador/              # Inno Setup, crear.py, publicar.py y llave pública
recursos/                # icono y JetBrains Mono
```

## Tecnologías

| Pieza | Tecnología |
|---|---|
| Interfaz | Rust 2024 · eframe/egui 0.38 (glow) · Phosphor Icons |
| Terminal | portable-pty · vte |
| Configuración | serde · toml |
| Actualizaciones | minisign |
| Instalador | Inno Setup 6 · GitHub Actions |

## Limitaciones

- Solo hay instalador para Windows. El código compila en Linux, pero no está probado ahí.
- El instalador no tiene firma digital de Windows, por eso SmartScreen puede advertirlo.
- Git Bash y WSL no avisan su carpeta actual, así que las pestañas nuevas no la heredan.
- En Windows 11, «Abrir en Krust» está dentro de «Mostrar más opciones».

## Participa

Krust está abierto a quien quiera sumarse, con código o sin él:

- **Prueba y cuenta:** reporta un error o propón una mejora en [Issues](https://github.com/pipodev06/krust/issues).
- **Programa:** empieza por la [guía para contribuir](CONTRIBUTING.md). Hace falta ayuda para probarlo en Linux y macOS.
- **Comparte:** si te sirve, deja una estrella al repositorio.

## Licencia

[MIT](LICENSE). Incluye JetBrains Mono (Nerd Fonts), con licencia [OFL](recursos/fuentes/OFL-JetBrainsMono.txt).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="imagenes/pie-oscuro.svg">
  <img src="imagenes/pie.svg" alt="Hecho por pipodev" width="100%">
</picture>
