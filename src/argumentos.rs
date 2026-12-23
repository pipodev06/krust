//! Argumentos de la línea de comandos: `krust [carpeta] [--perfil nombre]`.

use std::path::{Path, PathBuf};

pub const AYUDA: &str = "\
Krust, emulador de terminal

Uso: krust [carpeta] [opciones]

  carpeta             Abre una ventana en esa carpeta (por ejemplo: krust .)
  -p, --perfil NOMBRE Usa ese perfil en lugar del predeterminado
  -V, --version       Muestra la versión
  -h, --help          Muestra esta ayuda";

#[derive(Debug, Default, PartialEq)]
pub struct Argumentos {
    /// Carpeta pedida, ya absoluta y comprobada.
    pub carpeta: Option<String>,
    pub perfil: Option<String>,
    /// Problema con lo que se escribió; la ventana se abre igual y lo muestra.
    pub aviso: Option<String>,
    /// Se pidió algo concreto: no se recupera la sesión anterior.
    pub explicito: bool,
}

#[derive(Debug, PartialEq)]
pub enum Peticion {
    Abrir(Argumentos),
    Version,
    Ayuda,
}

/// Interpreta los argumentos (sin el nombre del programa); las rutas relativas parten de `actual`.
pub fn interpretar(lista: impl IntoIterator<Item = String>, actual: &Path) -> Peticion {
    let mut resultado = Argumentos::default();
    let mut lista = lista.into_iter();
    while let Some(argumento) = lista.next() {
        resultado.explicito = true;
        match argumento.as_str() {
            "-V" | "--version" => return Peticion::Version,
            "-h" | "--help" | "--ayuda" => return Peticion::Ayuda,
            "-p" | "--perfil" => match lista.next() {
                Some(nombre) => resultado.perfil = Some(nombre),
                None => resultado.aviso = Some("Falta el nombre después de --perfil.".to_owned()),
            },
            otro => {
                if let Some(nombre) = otro.strip_prefix("--perfil=") {
                    resultado.perfil = Some(nombre.to_owned());
                } else if otro.starts_with('-') {
                    resultado.aviso = Some(format!("Opción desconocida: {otro}"));
                } else {
                    match resolver_carpeta(otro, actual) {
                        Ok(carpeta) => resultado.carpeta = Some(carpeta),
                        Err(error) => resultado.aviso = Some(error),
                    }
                }
            }
        }
    }
    Peticion::Abrir(resultado)
}

/// Convierte lo escrito en una carpeta absoluta que existe. De un archivo se toma su carpeta.
fn resolver_carpeta(texto: &str, actual: &Path) -> Result<String, String> {
    // El Explorador pasa la raíz de una unidad como "C:\" y Windows lee la barra como parte
    // de la comilla: llega `C:"`.
    let limpio = match texto.strip_suffix('"') {
        Some(resto) => format!("{resto}\\"),
        None => texto.to_owned(),
    };
    let no_existe = || format!("No existe la carpeta «{limpio}».");
    let mut ruta: PathBuf = std::path::absolute(actual.join(&limpio)).map_err(|_| no_existe())?;
    if ruta.is_file() {
        ruta.pop();
    }
    if ruta.is_dir() {
        Ok(ruta.to_string_lossy().into_owned())
    } else {
        Err(no_existe())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn abrir(lista: &[&str], actual: &Path) -> Argumentos {
        match interpretar(lista.iter().map(|a| (*a).to_owned()), actual) {
            Peticion::Abrir(argumentos) => argumentos,
            otra => panic!("se esperaba abrir: {otra:?}"),
        }
    }

    fn proyecto() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
    }

    #[test]
    fn sin_argumentos_no_se_pide_nada() {
        assert_eq!(abrir(&[], proyecto()), Argumentos::default());
    }

    #[test]
    fn la_carpeta_puede_ser_relativa_o_un_archivo() {
        let raiz = proyecto().to_string_lossy().into_owned();
        assert_eq!(abrir(&["."], proyecto()).carpeta, Some(raiz.clone()));
        assert_eq!(abrir(&["Cargo.toml"], proyecto()).carpeta, Some(raiz));
        let src = proyecto().join("src").to_string_lossy().into_owned();
        assert_eq!(abrir(&["src"], proyecto()).carpeta, Some(src));
    }

    #[test]
    fn una_carpeta_inexistente_avisa_y_no_recupera_la_sesion() {
        let a = abrir(&["no_existe_jamas"], proyecto());
        assert!(a.carpeta.is_none() && a.explicito);
        assert!(a.aviso.unwrap().contains("no_existe_jamas"));
    }

    #[test]
    fn perfil_opciones_y_errores() {
        assert_eq!(
            abrir(&["--perfil", "Git Bash"], proyecto())
                .perfil
                .as_deref(),
            Some("Git Bash")
        );
        assert_eq!(
            abrir(&["--perfil=WSL"], proyecto()).perfil.as_deref(),
            Some("WSL")
        );
        assert!(abrir(&["--perfil"], proyecto()).aviso.is_some());
        assert!(abrir(&["--otra"], proyecto()).aviso.is_some());
        let version = interpretar(["--version".to_owned()], proyecto());
        assert_eq!(version, Peticion::Version);
    }

    #[test]
    #[cfg(windows)]
    fn la_raiz_de_una_unidad_llega_con_una_comilla() {
        assert_eq!(
            abrir(&["C:\""], proyecto()).carpeta.as_deref(),
            Some("C:\\")
        );
    }
}
