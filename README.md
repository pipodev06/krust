# Krust

Emulador de terminal en Rust (egui) para Windows, con pestañas, paneles divididos y un panel lateral que muestra qué hace cada sesión, los archivos mencionados en la salida, el estado de git y los servidores SSH.

## Instalar en Windows

Ejecuta `krust-X.Y.Z-instalador.exe`. Se instala solo para tu usuario, sin permisos de administrador. Al desinstalar se conserva la configuración.

El instalador no está firmado: si lo descargas de internet, SmartScreen puede advertirlo. Compara su SHA-256 con el publicado antes de continuar.

Se recomienda [PowerShell 7](https://learn.microsoft.com/powershell/scripting/install/installing-powershell-on-windows): `winget install Microsoft.PowerShell`. Sin él, Krust usa Windows PowerShell. El shell se cambia en Ajustes, sección Terminal, «Perfil predeterminado».

## Usar

```
krust                     recupera la sesión anterior
krust .                   abre una ventana en la carpeta actual
krust D:\proyectos        abre una ventana en esa carpeta
krust --perfil "Git Bash" usa ese perfil
```

En el Explorador: clic derecho en una carpeta, «Mostrar más opciones», «Abrir en Krust».

| Atajo | Acción |
|---|---|
| Ctrl+Mayús+P | Paleta con todos los comandos |
| Ctrl+Mayús+B | Panel lateral |
| Ctrl+Mayús+T / +W | Nueva pestaña / cerrar panel |
| Ctrl+Mayús+N | Mover la pestaña a una ventana nueva (también arrastrándola fuera de la barra) |
| Ctrl+Mayús+D / +E | Dividir a la derecha / abajo |
| Ctrl+Mayús+A | Ir al agente de IA que terminó o pide permiso |
| Ctrl+Mayús+F | Buscar en el historial |
| Ctrl+, | Ajustes |

## Archivos

En `%APPDATA%\krust` (en Linux y macOS, la carpeta de configuración del sistema):

- `config.toml`: configuración.
- `sesion.toml`: pestañas, paneles y carpetas. No guarda la salida ni los comandos. Se desactiva con `restaurar_sesion = false`.
- `fuentes`: fuentes añadidas en Ajustes.
- `errores.log`: cierres inesperados. Puede incluir fragmentos de lo que había en pantalla.

## Versiones nuevas

Krust consulta una vez al día la última versión publicada en GitHub (se apaga en Ajustes, Avanzado). Si hay una, lo dice en la barra inferior; no descarga nada sin que lo pidas, y solo instala lo que esté firmado con su llave.

Para publicar una versión:

1. Subir el número en `Cargo.toml` y la etiqueta `vX.Y.Z`. GitHub Actions genera el instalador, sin publicarlo.
2. `python instalador/publicar.py X.Y.Z` lo firma en tu equipo y lo publica en `krust-descargas`.

La primera vez hace falta crear la llave (`cargo install rsign2` y `rsign generate -p publica.txt -s ~/.krust/llave-privada.key`) y copiar la última línea de `publica.txt` a `instalador/llave-publica.txt`. Guarda una copia de la llave privada fuera del repositorio: sin ella, los Krust ya instalados no aceptarán más actualizaciones.

## Desarrollar

```
cargo run
cargo test
cargo clippy --all-targets
python instalador/crear.py    genera el instalador; requiere Inno Setup 6
```

Licencia MIT. Incluye JetBrains Mono (Nerd Fonts), con licencia OFL.
