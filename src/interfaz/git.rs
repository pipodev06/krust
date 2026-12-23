//! Estado de git de una carpeta, solo de lectura: rama, archivos cambiados, commits recientes de
//! todas las ramas y diferencias.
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
const MAX_COMMITS: usize = 80;
/// Hasta dónde se muestra una diferencia.
const MAX_LINEAS: usize = 5000;
const MAX_ANCHO: usize = 500;

pub struct Cambio {
    /// Letra de estado: `M` modificado, `A` agregado, `D` borrado, `R` renombrado, `?` nuevo,
    /// `U` en conflicto.
    pub estado: char,
    pub ruta: String,
    /// Líneas agregadas y quitadas; `None` en archivos nuevos o binarios.
    pub lineas: Option<(u32, u32)>,
}

/// Rama o etiqueta que apunta a un commit.
#[derive(Clone, PartialEq, Debug)]
pub enum Referencia {
    /// La rama en la que se está.
    Actual(String),
    Local(String),
    Remota(String),
    Etiqueta(String),
}

pub struct Commit {
    pub hash: String,
    pub corto: String,
    pub padres: Vec<String>,
    pub referencias: Vec<Referencia>,
    /// Segundos desde 1970.
    pub fecha: u64,
    pub asunto: String,
}

/// Archivo de un commit con sus líneas agregadas y quitadas (`None` si es binario).
pub struct ArchivoCambiado {
    pub ruta: String,
    pub lineas: Option<(u32, u32)>,
}

pub struct DetalleCommit {
    pub autor: String,
    pub mensaje: String,
    pub archivos: Vec<ArchivoCambiado>,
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

/// Opciones de toda diferencia: sin los programas que configure el repositorio.
const SIN_PROGRAMAS: [&str; 4] = [
    "--no-ext-diff",
    "--no-textconv",
    "--no-renames",
    "--no-color",
];

/// Ejecuta `git` en `directorio`; `Err(true)` si `git` no existe, `Err(false)` si falló.
fn git(directorio: &Path, raiz: &Path, args: &[&str]) -> Result<String, bool> {
    let mut orden = Command::new("git");
    orden
        .args(["-c", "core.quotepath=false"])
        // Defensa adicional a la aprobación del usuario.
        .args(["-c", "core.fsmonitor=false"])
        .args(["-c", "log.showSignature=false"])
        .args(["-c", "safe.bareRepository=explicit"])
        // Un archivo que empiece por «:» es un nombre, no un patrón.
        .arg("--literal-pathspecs")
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
    if directorio.is_empty() {
        return Resultado::SinRepositorio;
    }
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
    let (rama, adelante, atras, mut cambios) =
        git(&["status", "--porcelain=v1", "-b", "--ignore-submodules=all"])
            .map(|t| parsear_estado(&t))
            .unwrap_or_default();
    if !cambios.is_empty() {
        let mut argumentos = vec!["diff"];
        argumentos.extend(SIN_PROGRAMAS);
        argumentos.extend(["--numstat", "--ignore-submodules=all", "HEAD"]);
        let numeros = git(&argumentos).map(|t| parsear_numeros(&t));
        for archivo in numeros.unwrap_or_default() {
            if let Some(cambio) = cambios.iter_mut().find(|c| c.ruta == archivo.ruta) {
                cambio.lineas = archivo.lineas;
            }
        }
    }
    let maximo = MAX_COMMITS.to_string();
    let commits = git(&[
        "log",
        "-n",
        &maximo,
        "--decorate=full",
        "--pretty=format:%H%x1f%h%x1f%P%x1f%D%x1f%ct%x1f%s",
        "HEAD",
        "--branches",
        "--remotes",
        "--tags",
    ])
    .map(|t| ordenar(parsear_log(&t)))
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

/// Rama de la carpeta leyendo `.git/HEAD`, sin ejecutar `git`: no hace falta aprobar el
/// repositorio.
pub fn rama_de(directorio: &Path) -> Option<String> {
    if super::enlaces::es_de_red(directorio) {
        return None;
    }
    let raiz = buscar_raiz(directorio)?;
    let mut carpeta = raiz.join(".git");
    if carpeta.is_file() {
        // En un worktree o un submódulo, `.git` dice dónde está la carpeta de verdad.
        let texto = leer_inicio(&carpeta)?;
        carpeta = raiz.join(texto.strip_prefix("gitdir:")?.trim());
        if super::enlaces::es_de_red(&carpeta) {
            return None;
        }
    }
    let cabeza = leer_inicio(&carpeta.join("HEAD"))?;
    let cabeza = cabeza.trim();
    Some(match cabeza.strip_prefix("ref: ") {
        Some(nombre) => nombre
            .strip_prefix("refs/heads/")
            .unwrap_or(nombre)
            .to_owned(),
        None => cabeza.chars().take(7).collect(),
    })
}

fn leer_inicio(ruta: &Path) -> Option<String> {
    use std::io::Read;
    let mut texto = String::new();
    std::fs::File::open(ruta)
        .ok()?
        .take(4096)
        .read_to_string(&mut texto)
        .ok()?;
    Some(texto)
}

/// Autor, mensaje completo y archivos de un commit. En una unión, respecto a su primer padre.
pub fn detalle(raiz: &Path, hash: &str) -> Option<DetalleCommit> {
    let mut argumentos = vec!["show", "-m", "--first-parent"];
    argumentos.extend(SIN_PROGRAMAS);
    argumentos.extend(["--numstat", "--format=%an%x1f%b%x1e", hash, "--"]);
    let texto = git(raiz, raiz, &argumentos).ok()?;
    let (cabecera, numeros) = texto.split_once('\u{1e}')?;
    let (autor, mensaje) = cabecera.split_once('\u{1f}')?;
    Some(DetalleCommit {
        autor: autor.to_owned(),
        mensaje: mensaje.trim().to_owned(),
        archivos: parsear_numeros(numeros),
    })
}

/// Diferencias de un archivo: las de un commit o, sin él, las pendientes.
pub fn diferencia(raiz: &Path, commit: Option<&str>, ruta: &str) -> Option<Vec<String>> {
    let mut argumentos = match commit {
        Some(_) => vec!["show", "-m", "--first-parent", "--format="],
        None => vec!["diff"],
    };
    argumentos.extend(SIN_PROGRAMAS);
    argumentos.extend([commit.unwrap_or("HEAD"), "--", ruta]);
    let texto = git(raiz, raiz, &argumentos).ok()?;
    // La cabecera (`diff --git`, `index`, `---`, `+++`) repite el nombre del archivo.
    let mut lineas: Vec<String> = texto
        .lines()
        .skip_while(|l| !l.starts_with("@@") && !l.starts_with("Binary"))
        .take(MAX_LINEAS)
        .map(|l| l.replace('\t', "    ").chars().take(MAX_ANCHO).collect())
        .collect();
    if lineas.len() == MAX_LINEAS {
        lineas.push(format!("… se muestran las primeras {MAX_LINEAS} líneas"));
    }
    Some(lineas)
}

/// Líneas de `--numstat`: agregadas, quitadas y ruta, separadas por tabuladores.
fn parsear_numeros(texto: &str) -> Vec<ArchivoCambiado> {
    texto
        .lines()
        .filter_map(|linea| {
            let mut partes = linea.splitn(3, '\t');
            let (mas, menos) = (partes.next()?, partes.next()?);
            Some(ArchivoCambiado {
                ruta: partes.next()?.trim_matches('"').to_owned(),
                lineas: mas.parse().ok().zip(menos.parse().ok()),
            })
        })
        .collect()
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
                lineas: None,
            });
        }
    }
    (rama, adelante, atras, cambios)
}

/// Pone cada commit después de todos sus hijos y conserva el resto del orden. Git ordena por fecha,
/// y con fechas iguales puede dar primero al padre; `--topo-order` lo evita, pero recorre toda la
/// historia, que en un repositorio grande tarda segundos.
fn ordenar(mut pendientes: Vec<Commit>) -> Vec<Commit> {
    let mut ordenados = Vec::with_capacity(pendientes.len());
    while !pendientes.is_empty() {
        let siguiente = pendientes
            .iter()
            .position(|c| !pendientes.iter().any(|otro| otro.padres.contains(&c.hash)))
            .unwrap_or(0);
        ordenados.push(pendientes.remove(siguiente));
    }
    ordenados
}

/// Commits de `git log` con el formato que pide `consultar`.
pub fn parsear_log(texto: &str) -> Vec<Commit> {
    texto
        .lines()
        .filter_map(|linea| {
            let mut partes = linea.splitn(6, '\u{1f}');
            Some(Commit {
                hash: partes.next()?.to_owned(),
                corto: partes.next()?.to_owned(),
                padres: partes
                    .next()?
                    .split(' ')
                    .filter(|p| !p.is_empty())
                    .map(str::to_owned)
                    .collect(),
                referencias: parsear_referencias(partes.next()?),
                fecha: partes.next()?.parse().unwrap_or(0),
                asunto: partes.next()?.to_owned(),
            })
        })
        .collect()
}

/// `HEAD -> refs/heads/main, tag: refs/tags/v1, refs/remotes/origin/main`.
fn parsear_referencias(texto: &str) -> Vec<Referencia> {
    texto
        .split(", ")
        .filter_map(|r| {
            if let Some(rama) = r.strip_prefix("HEAD -> refs/heads/") {
                Some(Referencia::Actual(rama.to_owned()))
            } else if r == "HEAD" {
                Some(Referencia::Actual("HEAD".to_owned()))
            } else if let Some(rama) = r.strip_prefix("refs/heads/") {
                Some(Referencia::Local(rama.to_owned()))
            } else if let Some(etiqueta) = r.strip_prefix("tag: refs/tags/") {
                Some(Referencia::Etiqueta(etiqueta.to_owned()))
            } else {
                // `origin/HEAD` solo repite cuál es la rama principal del remoto.
                r.strip_prefix("refs/remotes/")
                    .filter(|r| !r.ends_with("/HEAD"))
                    .map(|r| Referencia::Remota(r.to_owned()))
            }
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
    fn un_padre_con_la_misma_fecha_va_despues_de_su_hijo() {
        let texto = "p\u{1f}p\u{1f}\u{1f}\u{1f}1\u{1f}\nu\u{1f}u\u{1f}m p\u{1f}\u{1f}1\u{1f}\nm\u{1f}m\u{1f}\u{1f}\u{1f}1\u{1f}";
        let orden: Vec<String> = ordenar(parsear_log(texto))
            .into_iter()
            .map(|c| c.hash)
            .collect();
        assert_eq!(orden, ["u", "p", "m"]);
    }

    #[test]
    fn lee_el_log() {
        let commits = parsear_log(
            "aaa111\u{1f}aaa\u{1f}bbb222 ccc333\u{1f}HEAD -> refs/heads/main, tag: refs/tags/v1, refs/remotes/origin/HEAD, refs/remotes/origin/main\u{1f}1700000000\u{1f}Unir algo\nbbb222\u{1f}bbb\u{1f}\u{1f}\u{1f}1600000000\u{1f}Inicio",
        );
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].padres, ["bbb222", "ccc333"]);
        assert_eq!(
            commits[0].referencias,
            [
                Referencia::Actual("main".to_owned()),
                Referencia::Etiqueta("v1".to_owned()),
                Referencia::Remota("origin/main".to_owned()),
            ]
        );
        assert!(commits[1].padres.is_empty() && commits[1].referencias.is_empty());
        assert_eq!(commits[1].asunto, "Inicio");
    }

    #[test]
    fn consulta_este_mismo_repositorio() {
        // El proyecto vive en un repositorio git; si el entorno no tiene `git`, no se comprueba.
        let proyecto = env!("CARGO_MANIFEST_DIR");
        let aprobados = HashSet::from([clave_de(Path::new(proyecto))]);
        let subcarpeta = format!("{proyecto}/src");
        match consultar(&subcarpeta, &aprobados) {
            Resultado::Repositorio(e) => {
                assert!(!e.rama.is_empty());
                let rama = rama_de(Path::new(&subcarpeta)).unwrap();
                assert!(e.rama == rama || e.rama.starts_with("HEAD"));
                let commit = &e.commits[0];
                let detalle = detalle(&e.raiz, &commit.hash).unwrap();
                assert!(!detalle.autor.is_empty());
                if let Some(archivo) = detalle.archivos.first() {
                    let lineas = diferencia(&e.raiz, Some(&commit.hash), &archivo.ruta);
                    assert!(!lineas.unwrap().is_empty());
                }
            }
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
