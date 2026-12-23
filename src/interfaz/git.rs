//! Estado de git de una carpeta, solo de lectura: rama, archivos cambiados y últimos commits.
//! Ejecuta `git` sin pasar por ningún shell y sin tomar bloqueos del repositorio.
//!
//! La configuración de un repositorio puede ordenar a `git` que ejecute programas (filtros,
//! `core.fsmonitor`), y la carpeta la anuncia la salida de la terminal: solo se consultan los
//! repositorios que el usuario aprobó.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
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
    /// El usuario todavía no aprobó este repositorio; trae su carpeta principal.
    SinConfianza(PathBuf),
    /// No se encontró el programa `git`.
    SinGit,
}

/// Ejecuta `git` en `directorio`; `Err(true)` si `git` no existe, `Err(false)` si falló.
fn git(directorio: &Path, raiz: &Path, args: &[&str]) -> Result<String, bool> {
    let mut orden = Command::new("git");
    orden
        .args(["-c", "core.quotepath=false"])
        // Defensa adicional a la aprobación del usuario.
        .args(["-c", "core.fsmonitor=false"])
        .args(["-c", "log.showSignature=false"])
        .args(["-c", "safe.bareRepository=explicit"])
        .args(args)
        .current_dir(directorio)
        .env("GIT_OPTIONAL_LOCKS", "0");
    // Que no use un repositorio de más arriba, distinto del aprobado.
    if let Some(padre) = raiz.parent() {
        orden.env("GIT_CEILING_DIRECTORIES", padre);
    }
    crate::pty::sin_ventana(&mut orden);
    match orden.output() {
        Ok(salida) if salida.status.success() => {
            Ok(String::from_utf8_lossy(&salida.stdout).into_owned())
        }
        Ok(_) => Err(false),
        Err(e) => Err(e.kind() == std::io::ErrorKind::NotFound),
    }
}

/// Carpeta principal del repositorio que contiene `directorio`, sin ejecutar `git`.
fn buscar_raiz(directorio: &Path) -> Option<&Path> {
    directorio.ancestors().find(|c| {
        let git = c.join(".git");
        !super::enlaces::es_de_red(&git) && git.exists()
    })
}

/// El `.git` es un archivo que remite a otro equipo (`gitdir: //equipo/carpeta`).
fn remite_a_la_red(raiz: &Path) -> bool {
    let puntero = raiz.join(".git");
    puntero.is_file()
        && std::fs::read_to_string(puntero).is_ok_and(|texto| {
            texto
                .strip_prefix("gitdir:")
                .is_some_and(|destino| super::enlaces::es_de_red(Path::new(destino.trim())))
        })
}

/// Forma en que se anota un repositorio aprobado: la misma carpeta da siempre el mismo texto.
pub fn clave_de(raiz: &Path) -> String {
    let texto = raiz.to_string_lossy();
    if cfg!(windows) {
        texto.replace('/', "\\").to_lowercase()
    } else {
        texto.into_owned()
    }
}

/// Consulta el estado del repositorio que contiene `directorio`, si está entre los `aprobados`
/// (claves de `clave_de`).
pub fn consultar(directorio: &str, aprobados: &HashSet<String>) -> Resultado {
    if super::enlaces::es_de_red(Path::new(directorio)) {
        return Resultado::CarpetaDeRed;
    }
    let Ok(directorio) = std::path::absolute(directorio) else {
        return Resultado::SinRepositorio;
    };
    let directorio = directorio.as_path();
    let Some(raiz) = buscar_raiz(directorio).filter(|_| directorio.is_dir()) else {
        return Resultado::SinRepositorio;
    };
    if !aprobados.contains(&clave_de(raiz)) {
        return Resultado::SinConfianza(raiz.to_owned());
    }
    if remite_a_la_red(raiz) {
        return Resultado::CarpetaDeRed;
    }
    let git = |args: &[&str]| git(directorio, raiz, args);
    let raiz = match git(&["rev-parse", "--show-toplevel"]) {
        Ok(texto) => PathBuf::from(texto.trim()),
        Err(true) => return Resultado::SinGit,
        Err(false) => return Resultado::SinRepositorio,
    };
    // `core.worktree` puede llevar la carpeta de trabajo a otro equipo.
    if super::enlaces::es_de_red(&raiz) {
        return Resultado::CarpetaDeRed;
    }
    let (rama, adelante, atras, cambios) =
        git(&["status", "--porcelain=v1", "-b", "--ignore-submodules=all"])
            .map(|t| parsear_estado(&t))
            .unwrap_or_default();
    let formato = "--pretty=format:%h%x1f%s%x1f%cr";
    let commits = git(&["log", "-n", &MAX_COMMITS.to_string(), formato])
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
        let proyecto = env!("CARGO_MANIFEST_DIR");
        let aprobados = HashSet::from([clave_de(Path::new(proyecto))]);
        let subcarpeta = format!("{proyecto}/src");
        match consultar(&subcarpeta, &aprobados) {
            Resultado::Repositorio(e) => assert!(!e.rama.is_empty()),
            Resultado::SinGit | Resultado::SinRepositorio => {}
            Resultado::CarpetaDeRed | Resultado::SinConfianza(_) => {
                panic!("la carpeta del proyecto es local y está aprobada")
            }
        }
    }

    #[test]
    fn sin_aprobacion_no_se_ejecuta_nada_del_repositorio() {
        let carpeta = std::env::temp_dir().join(format!("krust_git_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&carpeta);
        std::fs::create_dir_all(carpeta.join(".git")).unwrap();
        let texto = carpeta.to_string_lossy();
        assert!(matches!(
            consultar(&texto, &HashSet::new()),
            Resultado::SinConfianza(raiz) if raiz == carpeta
        ));
        // Aprobado, pero su `.git` remite a otro equipo.
        std::fs::remove_dir(carpeta.join(".git")).unwrap();
        std::fs::write(carpeta.join(".git"), "gitdir: //localhost/c$/x\n").unwrap();
        if cfg!(windows) {
            let aprobados = HashSet::from([clave_de(&carpeta)]);
            assert!(matches!(
                consultar(&texto, &aprobados),
                Resultado::CarpetaDeRed
            ));
        }
        std::fs::remove_dir_all(carpeta).ok();
    }

    #[test]
    #[cfg(windows)]
    fn no_consulta_carpetas_de_red() {
        assert!(matches!(
            consultar(r"\\localhost\c$", &HashSet::new()),
            Resultado::CarpetaDeRed
        ));
    }
}
