# Contribuir a Krust

Gracias por querer sumarte. No hace falta ser experto en Rust: probar, reportar y mejorar textos también ayuda.

## Reportar un error

Abre un [issue](https://github.com/pipodev06/krust/issues) con:

- La versión (`krust --version`), tu Windows y el shell que usas.
- Los pasos para repetirlo, qué esperabas y qué pasó.
- Una captura, si se ve en pantalla.

Si adjuntas `errores.log`, revísalo antes: puede incluir texto de tu terminal. No publiques contraseñas ni llaves.

## Proponer un cambio

1. Si es grande (una función nueva, otra dependencia o un cambio de diseño), abre primero un issue para conversarlo.
2. Haz un fork, crea una rama y trabaja ahí.
3. Comprueba que todo pasa:

   ```powershell
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test
   ```

4. Abre un pull request que diga qué cambia, por qué y cómo lo probaste. Si se nota en pantalla, agrega una captura.

## Estilo

- Código, comentarios, textos y commits en español.
- Sin `unwrap` ni `expect` fuera de las pruebas; cada `unsafe` explica su razón con `// SAFETY:`.
- Los colores salen de la paleta del tema, para que se vea bien en claro y oscuro.
- Pruebas para la lógica que puede romperse sin que se note.

Las funciones y decisiones del proyecto están en [ESPECIFICACIONES.md](ESPECIFICACIONES.md). Lo que aportes se publica con la licencia [MIT](LICENSE).
