//! Estado de git de una carpeta, solo de lectura: rama, archivos cambiados, commits recientes de
//! todas las ramas y diferencias.
//! Ejecuta `git` sin pasar por ningún shell y sin tomar bloqueos del repositorio.
//!
//! La configuración de un repositorio puede ordenar a `git` que ejecute programas (filtros,
//! `core.fsmonitor`), y la carpeta la anuncia la salida de la terminal: solo se consultan los
//! repositorios que el usuario aprobó.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::SystemTime;

use super::comparar;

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

/// Dónde están los archivos del repositorio: `core.worktree` puede llevarlos a otra carpeta.
fn carpeta_de_trabajo(directorio: &Path, raiz: &Path) -> Result<PathBuf, bool> {
    git(directorio, raiz, &["rev-parse", "--show-toplevel"]).map(|t| PathBuf::from(t.trim()))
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
    let raiz = match carpeta_de_trabajo(directorio, raiz) {
        Ok(carpeta) => carpeta,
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

/// Cómo estaba un repositorio en un momento dado, para saber qué cambió después.
pub struct Base {
    pub raiz: PathBuf,
    /// Último commit que había.
    hash: String,
    /// Archivos que ya tenían cambios.
    previos: HashMap<String, Previo>,
}

/// Un archivo que ya estaba distinto del último commit al tomar la base.
struct Previo {
    /// Fecha y tamaño; `None` si estaba borrado.
    huella: Option<(SystemTime, u64)>,
    /// Lo que contenía. `None` si es binario, muy grande o ya no cabía en la memoria reservada.
    texto: Option<String>,
}

/// Lo que se guarda en memoria de los archivos que ya tenían cambios: por archivo y en total.
const MAX_TEXTO: u64 = 1024 * 1024;
const MAX_TEXTOS: usize = 16 * 1024 * 1024;

/// Contenido de un archivo de texto normal; vacío si no existe.
fn leer_texto(ruta: &Path) -> Option<String> {
    match std::fs::symlink_metadata(ruta) {
        Ok(datos) if datos.is_file() && datos.len() <= MAX_TEXTO => {
            let texto = String::from_utf8(std::fs::read(ruta).ok()?).ok()?;
            (!texto.contains('\0')).then_some(texto)
        }
        Ok(_) => None,
        Err(error) => (error.kind() == std::io::ErrorKind::NotFound).then(String::new),
    }
}

/// El árbol vacío de git: con qué comparar un repositorio sin commits.
const ARBOL_VACIO: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

fn huella(ruta: &Path) -> Option<(SystemTime, u64)> {
    let datos = std::fs::symlink_metadata(ruta).ok()?;
    Some((datos.modified().ok()?, datos.len()))
}

/// Carpeta principal del repositorio de `directorio`, si es local. Dice si está aprobado.
pub fn repositorio_de(directorio: &str, aprobados: &HashSet<String>) -> Option<(PathBuf, bool)> {
    let directorio = Path::new(directorio);
    if directorio.as_os_str().is_empty() || super::enlaces::es_de_red(directorio) {
        return None;
    }
    let raiz = buscar_raiz(directorio)?.to_owned();
    let aprobado = aprobados.contains(&clave_de(&raiz));
    Some((raiz, aprobado))
}

/// Anota cómo está ahora el repositorio de `directorio`, si está aprobado. Solo lee.
pub fn tomar_base(directorio: &str, aprobados: &HashSet<String>) -> Option<Base> {
    let (raiz, aprobado) = repositorio_de(directorio, aprobados)?;
    if !aprobado || remite_a_la_red(&raiz) {
        return None;
    }
    let raiz = carpeta_de_trabajo(&raiz, &raiz).ok()?;
    if super::enlaces::es_de_red(&raiz) {
        return None;
    }
    let hash = git(&raiz, &raiz, &["rev-parse", "--verify", "HEAD"])
        .map_or_else(|_| ARBOL_VACIO.to_owned(), |t| t.trim().to_owned());
    let mut libre = MAX_TEXTOS;
    let previos = archivos_distintos(&raiz, &hash)?
        .into_iter()
        .map(|c| {
            let ruta = raiz.join(&c.ruta);
            let huella = huella(&ruta);
            let texto = Some(())
                .filter(|()| huella.is_none_or(|(_, tam)| tam <= libre as u64))
                .and_then(|()| leer_texto(&ruta));
            libre = libre.saturating_sub(texto.as_ref().map_or(0, String::len));
            (c.ruta, Previo { huella, texto })
        })
        .collect();
    Some(Base {
        raiz,
        hash,
        previos,
    })
}

/// Archivos que cambiaron después de tomar la base, estén en un commit o no. Los que ya tenían
/// cambios se comparan con lo que contenían entonces, así que también salen los que volvieron al
/// último commit o se borraron.
pub fn cambios_desde(base: &Base) -> Option<Vec<Cambio>> {
    let (antes, mut cambios): (Vec<Cambio>, Vec<Cambio>) =
        archivos_distintos(&base.raiz, &base.hash)?
            .into_iter()
            .partition(|c| base.previos.contains_key(&c.ruta));
    for (ruta, previo) in &base.previos {
        let archivo = base.raiz.join(ruta);
        let ahora = huella(&archivo);
        if ahora == previo.huella {
            continue;
        }
        let lineas = match (&previo.texto, leer_texto(&archivo)) {
            // Se guardó de nuevo sin cambiar nada.
            (Some(viejo), Some(nuevo)) if *viejo == nuevo && ahora.is_some() => continue,
            (Some(viejo), Some(nuevo)) => Some(comparar::contar(viejo, &nuevo)),
            _ => antes
                .iter()
                .find(|c| c.ruta == *ruta)
                .and_then(|c| c.lineas),
        };
        cambios.push(Cambio {
            estado: match (previo.huella, ahora) {
                (None, _) => 'A',
                (_, None) => 'D',
                _ => 'M',
            },
            ruta: ruta.clone(),
            lineas,
        });
    }
    cambios.sort_by(|a, b| a.ruta.cmp(&b.ruta));
    cambios.truncate(MAX_CAMBIOS);
    Some(cambios)
}

/// Archivos que no están igual que en un commit, incluidos los nuevos sin seguimiento.
fn archivos_distintos(raiz: &Path, hash: &str) -> Option<Vec<Cambio>> {
    let mut argumentos = vec!["diff"];
    argumentos.extend(SIN_PROGRAMAS);
    argumentos.extend(["--raw", "--numstat", "--ignore-submodules=all", hash, "--"]);
    let mut cambios = parsear_distintos(&git(raiz, raiz, &argumentos).ok()?);
    let nuevos = git(raiz, raiz, &["ls-files", "--others", "--exclude-standard"]).ok()?;
    cambios.extend(nuevos.lines().map(|ruta| Cambio {
        estado: '?',
        ruta: ruta.trim_matches('"').to_owned(),
        lineas: None,
    }));
    Some(cambios)
}

/// Salida de `git diff --raw --numstat`: primero el estado de cada archivo y luego sus líneas.
fn parsear_distintos(texto: &str) -> Vec<Cambio> {
    let mut cambios: Vec<Cambio> = texto
        .lines()
        .filter_map(|linea| {
            let (datos, ruta) = linea.strip_prefix(':')?.split_once('\t')?;
            Some(Cambio {
                estado: datos.rsplit(' ').next()?.chars().next()?,
                ruta: ruta.trim_matches('"').to_owned(),
                lineas: None,
            })
        })
        .collect();
    let numeros: HashMap<String, Option<(u32, u32)>> = parsear_numeros(texto)
        .into_iter()
        .map(|a| (a.ruta, a.lineas))
        .collect();
    for cambio in &mut cambios {
        cambio.lineas = numeros.get(&cambio.ruta).copied().flatten();
    }
    cambios
}

/// Con qué se compara un archivo.
#[derive(Clone)]
pub enum Contra {
    /// Los cambios sin commit.
    Pendiente,
    /// Lo que hizo un commit.
    Commit(String),
    /// Todo lo que cambió desde una base.
    Desde(Arc<Base>),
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

/// Diferencias de un archivo, en líneas.
pub fn diferencia(raiz: &Path, contra: &Contra, ruta: &str) -> Option<Vec<String>> {
    // Lo que el archivo ya tenía cambiado antes de la base no está en ningún commit.
    if let Contra::Desde(base) = contra
        && let Some(viejo) = base.previos.get(ruta).and_then(|p| p.texto.as_ref())
        && let Some(nuevo) = leer_texto(&raiz.join(ruta))
    {
        return Some(recortar(comparar::diferencias(viejo, &nuevo).into_iter()));
    }
    let (mut argumentos, hash) = match contra {
        Contra::Pendiente => (vec!["diff"], "HEAD"),
        Contra::Commit(hash) => (
            vec!["show", "-m", "--first-parent", "--format="],
            hash.as_str(),
        ),
        Contra::Desde(base) => (vec!["diff"], base.hash.as_str()),
    };
    argumentos.extend(SIN_PROGRAMAS);
    argumentos.extend([hash, "--", ruta]);
    let texto = git(raiz, raiz, &argumentos).ok()?;
    // La cabecera (`diff --git`, `index`, `---`, `+++`) repite el nombre del archivo.
    Some(recortar(
        texto
            .lines()
            .skip_while(|l| !l.starts_with("@@") && !l.starts_with("Binary"))
            .map(str::to_owned),
    ))
}

/// Deja las diferencias en un tamaño que se pueda mostrar.
fn recortar(lineas: impl Iterator<Item = String>) -> Vec<String> {
    let mut lineas: Vec<String> = lineas
        .take(MAX_LINEAS)
        .map(|l| l.replace('\t', "    ").chars().take(MAX_ANCHO).collect())
        .collect();
    if lineas.len() == MAX_LINEAS {
        lineas.push(format!("… se muestran las primeras {MAX_LINEAS} líneas"));
    }
    lineas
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
                    let lineas =
                        diferencia(&e.raiz, &Contra::Commit(commit.hash.clone()), &archivo.ruta);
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
    fn la_base_separa_lo_que_ya_estaba_de_lo_que_cambia_despues() {
        let carpeta = std::env::temp_dir().join(format!("krust_base_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&carpeta);
        std::fs::create_dir_all(&carpeta).unwrap();
        let orden = |args: &[&str]| git(&carpeta, &carpeta, args);
        if orden(&["init", "-q"]).is_err() {
            return;
        }
        let escribir = |nombre: &str, texto: &str| {
            std::fs::write(carpeta.join(nombre), texto).unwrap();
        };
        let confirmar = || {
            orden(&["add", "-A"]).unwrap();
            let autor = ["-c", "user.name=x", "-c", "user.email=x@example.com"];
            let args = [&autor[..], &["commit", "-qm", "x"]].concat();
            orden(&args).unwrap();
        };
        for nombre in ["a", "b", "c", "d"] {
            escribir(nombre, "uno\n");
        }
        confirmar();
        escribir("a", "uno\nantes\n");
        escribir("b", "uno\nantes\n");
        escribir("nuevo_de_antes", "x\n");
        escribir("d", "uno\nantes\n");
        escribir("notas", "mías\n");

        let texto = carpeta.to_string_lossy().into_owned();
        let aprobados = HashSet::from([clave_de(&carpeta)]);
        assert!(tomar_base(&texto, &HashSet::new()).is_none());
        let base = Arc::new(tomar_base(&texto, &aprobados).unwrap());
        assert!(cambios_desde(&base).unwrap().is_empty());

        escribir("b", "uno\nantes\ndespués\n");
        escribir("c", "dos\n");
        // El agente descarta lo que estaba sin commit y borra un archivo sin seguimiento.
        orden(&["checkout", "-q", "--", "d"]).unwrap();
        std::fs::remove_file(carpeta.join("notas")).unwrap();
        escribir("nuevo", "x\n");
        let ver = || {
            let mut vistos: Vec<(char, String)> = cambios_desde(&base)
                .unwrap()
                .into_iter()
                .map(|c| (c.estado, c.ruta))
                .collect();
            vistos.sort_by(|a, b| a.1.cmp(&b.1));
            vistos
        };
        let esperados = [
            ('M', "b"),
            ('M', "c"),
            ('M', "d"),
            ('D', "notas"),
            ('?', "nuevo"),
        ];
        assert_eq!(ver(), esperados.map(|(e, r)| (e, r.to_owned())));
        // Aunque el agente haga commit, sus cambios siguen a la vista.
        confirmar();
        assert!(ver().contains(&('A', "nuevo".to_owned())));
        let lineas = diferencia(&base.raiz, &Contra::Desde(Arc::clone(&base)), "c").unwrap();
        assert!(lineas.contains(&"+dos".to_owned()));
        // De lo que ya estaba cambiado solo sale lo posterior.
        let contra = Contra::Desde(Arc::clone(&base));
        let lineas = diferencia(&base.raiz, &contra, "b").unwrap();
        assert_eq!(lineas[1..], [" uno", " antes", "+después"]);
        std::fs::remove_dir_all(carpeta).ok();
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
