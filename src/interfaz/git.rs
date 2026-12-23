//! Estado de git de una carpeta, solo de lectura: rama, archivos cambiados y últimos commits.
//! Ejecuta `git` sin pasar por ningún shell y sin tomar bloqueos del repositorio.

use std::path::PathBuf;
use std::process::Command;

/// Máximo de archivos cambiados que se listan.
const MAX_CAMBIOS: usize = 200;
/// Cuántos commits recientes se piden.
const MAX_COMMITS: usize = 15;

pub struct Cambio {
    /// Letra de estado: `M` modificado, `A` agregado, `D` borrado, `R` renombrado, `?` nuevo,
    /// `U` en conflicto.
    pub estado: char,
    pub ruta: String,
}

pub struct Commit {
    pub hash: String,
    pub asunto: String,
    pub hace: String,
}

pub struct Estado {
    pub raiz: PathBuf,
    pub rama: String,
    pub adelante: u32,
    pub atras: u32,
    pub cambios: Vec<Cambio>,
    pub commits: Vec<Commit>,
}

pub enum Resultado {
    Repositorio(Estado),
    /// La carpeta no pertenece a ningún repositorio.
    SinRepositorio,
    /// La carpeta está en otro equipo y no se consulta (ver `enlaces::es_de_red`).
    CarpetaDeRed,
    /// No se encontró el programa `git`.
    SinGit,
}

/// Ejecuta `git` en `directorio`; `Err(true)` si `git` no existe, `Err(false)` si falló.
fn git(directorio: &str, args: &[&str]) -> Result<String, bool> {
    let mut orden = Command::new("git");
    orden
        .args(["-c", "core.quotepath=false"])
        .args(args)
        .current_dir(directorio)
        .env("GIT_OPTIONAL_LOCKS", "0");
    crate::pty::sin_ventana(&mut orden);
    match orden.output() {
        Ok(salida) if salida.status.success() => {
            Ok(String::from_utf8_lossy(&salida.stdout).into_owned())
        }
        Ok(_) => Err(false),
        Err(e) => Err(e.kind() == std::io::ErrorKind::NotFound),
    }
}

/// Consulta el estado del repositorio que contiene `directorio`.
pub fn consultar(directorio: &str) -> Resultado {
    if super::enlaces::es_de_red(std::path::Path::new(directorio)) {
        return Resultado::CarpetaDeRed;
    }
    if directorio.trim().is_empty() || !std::path::Path::new(directorio).is_dir() {
        return Resultado::SinRepositorio;
    }
    let raiz = match git(directorio, &["rev-parse", "--show-toplevel"]) {
        Ok(texto) => PathBuf::from(texto.trim()),
        Err(true) => return Resultado::SinGit,
        Err(false) => return Resultado::SinRepositorio,
    };
    let (rama, adelante, atras, cambios) = git(directorio, &["status", "--porcelain=v1", "-b"])
        .map(|t| parsear_estado(&t))
        .unwrap_or_default();
    let formato = "--pretty=format:%h%x1f%s%x1f%cr";
    let commits = git(
        directorio,
        &["log", "-n", &MAX_COMMITS.to_string(), formato],
    )
    .map(|t| parsear_log(&t))
    .unwrap_or_default();
    Resultado::Repositorio(Estado {
        raiz,
        rama,
        adelante,
        atras,
        cambios,
        commits,
    })
}

/// Rama, commits por delante y por detrás, y archivos cambiados de `git status --porcelain -b`.
pub fn parsear_estado(texto: &str) -> (String, u32, u32, Vec<Cambio>) {
    let (mut rama, mut adelante, mut atras) = (String::new(), 0, 0);
    let mut cambios = Vec::new();
    for linea in texto.lines() {
        if let Some(resto) = linea.strip_prefix("## ") {
            let resto = resto
                .strip_prefix("No commits yet on ")
                .or_else(|| resto.strip_prefix("Initial commit on "))
                .unwrap_or(resto);
            rama = resto
                .split("...")
                .next()
                .unwrap_or(resto)
                .split(' ')
                .next()
                .unwrap_or("")
                .to_owned();
            if resto.starts_with("HEAD (no branch)") {
                rama = "HEAD (sin rama)".to_owned();
            }
            let numero_tras = |clave: &str| {
                resto
                    .split(clave)
                    .nth(1)
                    .and_then(|r| r.split([',', ']']).next())
                    .and_then(|n| n.trim().parse::<u32>().ok())
                    .unwrap_or(0)
            };
            adelante = numero_tras("ahead ");
            atras = numero_tras("behind ");
        } else if linea.len() > 3 && cambios.len() < MAX_CAMBIOS {
            let (xy, ruta) = linea.split_at(2);
            let ruta = ruta.trim_start();
            // En un renombrado sale «origen -> destino»: interesa el destino.
            let ruta = ruta.rsplit(" -> ").next().unwrap_or(ruta);
            let ruta = ruta.trim_matches('"');
            let mut letras = xy.chars();
            let (x, y) = (letras.next().unwrap_or(' '), letras.next().unwrap_or(' '));
            let estado = if xy == "??" {
                '?'
            } else if x == 'U' || y == 'U' || xy == "AA" || xy == "DD" {
                'U'
            } else if y != ' ' {
                y
            } else {
                x
            };
            cambios.push(Cambio {
                estado,
                ruta: ruta.to_owned(),
            });
        }
    }
    (rama, adelante, atras, cambios)
}

/// Commits de `git log --pretty=format:%h%x1f%s%x1f%cr`.
pub fn parsear_log(texto: &str) -> Vec<Commit> {
    texto
        .lines()
        .filter_map(|linea| {
            let mut partes = linea.split('\u{1f}');
            Some(Commit {
                hash: partes.next()?.to_owned(),
                asunto: partes.next()?.to_owned(),
                hace: partes.next().unwrap_or("").to_owned(),
            })
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lee_rama_adelante_atras_y_cambios() {
        let texto = "## main...origin/main [ahead 2, behind 1]\n M src/a.rs\nA  nuevo.txt\n?? sin seguir.md\nR  viejo.rs -> nuevo.rs\nUU conflicto.rs\n D borrado.rs\n";
        let (rama, adelante, atras, cambios) = parsear_estado(texto);
        assert_eq!((rama.as_str(), adelante, atras), ("main", 2, 1));
        let vistos: Vec<(char, &str)> = cambios
            .iter()
            .map(|c| (c.estado, c.ruta.as_str()))
            .collect();
        assert_eq!(
            vistos,
            [
                ('M', "src/a.rs"),
                ('A', "nuevo.txt"),
                ('?', "sin seguir.md"),
                ('R', "nuevo.rs"),
                ('U', "conflicto.rs"),
                ('D', "borrado.rs"),
            ]
        );
    }

    #[test]
    fn rama_sin_remoto_y_repositorio_vacio() {
        assert_eq!(parsear_estado("## cambios-propios\n").0, "cambios-propios");
        assert_eq!(parsear_estado("## No commits yet on main\n").0, "main");
        assert_eq!(parsear_estado("## HEAD (no branch)\n").0, "HEAD (sin rama)");
    }

    #[test]
    fn lee_el_log() {
        let commits = parsear_log(
            "abc123\u{1f}Arreglar algo\u{1f}hace 2 horas\nfff000\u{1f}Otra cosa\u{1f}ayer",
        );
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].hash, "abc123");
        assert_eq!(commits[1].asunto, "Otra cosa");
    }

    #[test]
    fn consulta_este_mismo_repositorio() {
        // El proyecto vive en un repositorio git; si el entorno no tiene `git`, no se comprueba.
        match consultar(env!("CARGO_MANIFEST_DIR")) {
            Resultado::Repositorio(e) => assert!(!e.rama.is_empty()),
            Resultado::SinGit | Resultado::SinRepositorio => {}
            Resultado::CarpetaDeRed => panic!("la carpeta del proyecto es local"),
        }
    }

    #[test]
    #[cfg(windows)]
    fn no_consulta_carpetas_de_red() {
        assert!(matches!(
            consultar(r"\\localhost\c$"),
            Resultado::CarpetaDeRed
        ));
    }
}
