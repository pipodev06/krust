//! Enlaces en la salida de la terminal: URLs y rutas de archivo (`src/main.rs:12:5`) que se
//! abren con Ctrl+clic.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// Lo que parece ser el texto bajo el puntero, antes de comprobar que exista.
#[derive(Clone, PartialEq, Debug)]
pub enum Objetivo {
    Url(String),
    Ruta {
        texto: String,
        linea: Option<u32>,
        columna: Option<u32>,
    },
}

/// Un enlace comprobado y listo para abrir.
#[derive(Clone, PartialEq, Debug)]
pub enum Destino {
    Url(String),
    Archivo {
        ruta: PathBuf,
        linea: Option<u32>,
        columna: Option<u32>,
    },
}

/// Texto enlazable encontrado en una fila: columnas `inicio..fin` (fin excluido).
#[derive(Clone, PartialEq, Debug)]
pub struct Enlace {
    pub inicio: usize,
    pub fin: usize,
    pub objetivo: Objetivo,
}

/// Caracteres que cortan un enlace: espacios y los que suelen envolver rutas y URLs.
pub fn es_borde(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | '`' | '<' | '>' | '|' | '(' | ')' | '[' | ']' | '{' | '}'
        )
}

/// Busca el enlace que contiene la columna dada. `celdas` es la fila completa, con `'\0'`
/// en la segunda celda de los caracteres anchos.
pub fn buscar(celdas: &[char], columna: usize) -> Option<Enlace> {
    if columna >= celdas.len() || es_borde(celdas[columna]) {
        return None;
    }
    let mut inicio = columna;
    while inicio > 0 && !es_borde(celdas[inicio - 1]) {
        inicio -= 1;
    }
    let mut fin = columna + 1;
    while fin < celdas.len() && !es_borde(celdas[fin]) {
        fin += 1;
    }
    // La puntuación del final suele ser de la frase, no del enlace.
    while fin > inicio && matches!(celdas[fin - 1], '.' | ',' | ';' | ':' | '!' | '?') {
        fin -= 1;
    }
    if columna >= fin {
        return None;
    }
    let texto: String = celdas[inicio..fin].iter().filter(|c| **c != '\0').collect();
    clasificar(&texto).map(|objetivo| Enlace {
        inicio,
        fin,
        objetivo,
    })
}

fn clasificar(texto: &str) -> Option<Objetivo> {
    for esquema in ["http://", "https://"] {
        // `get` y no un corte directo: el límite puede caer dentro de una letra con tilde.
        if texto.len() > esquema.len()
            && texto
                .get(..esquema.len())
                .is_some_and(|inicio| inicio.eq_ignore_ascii_case(esquema))
        {
            return Some(Objetivo::Url(texto.to_owned()));
        }
    }
    let (ruta, linea, columna) = separar_posicion(texto);
    let con_separador = ruta.contains(['/', '\\']);
    let con_extension = ruta.rsplit_once('.').is_some_and(|(nombre, extension)| {
        !nombre.is_empty()
            && !extension.is_empty()
            && extension.chars().all(|c| c.is_ascii_alphanumeric())
    });
    if ruta.is_empty() || ruta.contains("://") || !(con_separador || con_extension) {
        return None;
    }
    Some(Objetivo::Ruta {
        texto: ruta.to_owned(),
        linea,
        columna,
    })
}

/// Separa `ruta:linea:columna`. Una letra sola antes de los dos puntos es una unidad de
/// Windows (`C:\x`), no una posición.
fn separar_posicion(texto: &str) -> (&str, Option<u32>, Option<u32>) {
    let mut resto = texto;
    let mut numeros = Vec::new();
    while numeros.len() < 2 {
        let Some((antes, despues)) = resto.rsplit_once(':') else {
            break;
        };
        let es_numero = !despues.is_empty() && despues.chars().all(|c| c.is_ascii_digit());
        let es_unidad = antes.len() == 1 && antes.chars().all(|c| c.is_ascii_alphabetic());
        if !es_numero || antes.is_empty() || es_unidad {
            break;
        }
        numeros.push(despues.parse().ok());
        resto = antes;
    }
    match numeros.len() {
        1 => (resto, numeros[0], None),
        2 => (resto, numeros[1], numeros[0]),
        _ => (resto, None, None),
    }
}

/// La ruta apunta a otro equipo (`\\equipo\carpeta`). Las rutas salen de lo que escriben los
/// programas, y en Windows con solo comprobar si una existe se envían las credenciales del
/// usuario a ese equipo: hay que descartarlas antes de tocar el disco.
///
/// También lo es una ruta local que pasa por un enlace simbólico hacia otro equipo.
pub fn es_de_red(ruta: &Path) -> bool {
    if !cfg!(windows) {
        return false;
    }
    if nombra_otro_equipo(ruta) {
        return true;
    }
    let Ok(absoluta) = std::path::absolute(ruta) else {
        return true;
    };
    ENLACES_LEIDOS.with_borrow_mut(|(desde, leidos)| {
        if desde.elapsed() > VIGENCIA {
            leidos.clear();
            *desde = Instant::now();
        }
        enlaza_a_la_red(&absoluta, |parte| {
            if let Some(leido) = leidos.get(parte) {
                return leido.clone();
            }
            let leido = leer_enlace(parte);
            leidos.insert(parte.to_owned(), leido.clone());
            leido
        })
    })
}

/// Destino de un enlace: `None` si la ruta no es un enlace y `Some(None)` si no se pudo leer.
type Leido = Option<Option<PathBuf>>;

/// Tiempo que vale lo leído. Las rutas de una misma salida comparten casi todas sus carpetas.
const VIGENCIA: Duration = Duration::from_secs(1);

thread_local! {
    static ENLACES_LEIDOS: RefCell<(Instant, HashMap<PathBuf, Leido>)> =
        RefCell::new((Instant::now(), HashMap::new()));
}

/// Mira el enlace en sí, sin visitar su destino.
fn leer_enlace(ruta: &Path) -> Leido {
    std::fs::symlink_metadata(ruta)
        .is_ok_and(|m| m.is_symlink())
        .then(|| std::fs::read_link(ruta).ok())
}

/// Recorre la ruta desde la raíz y sigue sus enlaces hasta saber si alguno sale del equipo.
fn enlaza_a_la_red(ruta: &Path, mut leer: impl FnMut(&Path) -> Leido) -> bool {
    /// Enlaces que se siguen como mucho: los que forman un ciclo no terminan nunca.
    const MAXIMO: usize = 40;
    let mut pendiente = ruta.to_owned();
    for _ in 0..MAXIMO {
        let mut recorrido = PathBuf::new();
        let mut partes = pendiente.components();
        let destino = loop {
            match partes.next() {
                None => return false,
                Some(Component::ParentDir) => {
                    recorrido.pop();
                    continue;
                }
                Some(parte) => recorrido.push(parte),
            }
            if let Some(destino) = leer(&recorrido) {
                break destino;
            }
        };
        let Some(destino) = destino else {
            return true;
        };
        // Windows entrega los destinos locales como `\\?\C:\...` y los de red como `\\?\UNC\...`.
        let texto = destino.to_string_lossy();
        // Otras formas (`\\?\GLOBALROOT\...`) también pueden salir del equipo: solo vale una unidad.
        let local = texto.strip_prefix(r"\\?\").is_some_and(|resto| {
            let unidad = resto.as_bytes();
            resto.to_lowercase().starts_with("volume{")
                || (unidad.len() >= 2 && unidad[0].is_ascii_alphabetic() && unidad[1] == b':')
        });
        if !local && nombra_otro_equipo(&destino) {
            return true;
        }
        recorrido.pop();
        pendiente = recorrido.join(&destino).join(partes.as_path());
    }
    true
}

fn nombra_otro_equipo(ruta: &Path) -> bool {
    let texto = ruta.to_string_lossy().replace('/', "\\");
    // `\\` incluye también `\\?\UNC\`; `\??\` es la forma interna de lo mismo.
    texto.starts_with(r"\\") || texto.starts_with(r"\??\")
}

/// Convierte lo detectado en algo abrible: las rutas deben existir (relativas a `directorio`,
/// o a la carpeta personal si no se conoce), así no se subraya cualquier palabra con punto. Las de red
/// no se comprueban ni se abren.
pub fn resolver(objetivo: &Objetivo, directorio: &str) -> Option<Destino> {
    match objetivo {
        Objetivo::Url(url) => Some(Destino::Url(url.clone())),
        Objetivo::Ruta {
            texto,
            linea,
            columna,
        } => {
            let inicio = std::env::home_dir();
            let mut ruta = PathBuf::from(texto);
            if let Some(resto) = texto
                .strip_prefix("~/")
                .or_else(|| texto.strip_prefix("~\\"))
            {
                ruta = inicio.clone()?.join(resto);
            }
            if !ruta.is_absolute() {
                let base = if directorio.trim().is_empty() {
                    inicio?
                } else {
                    PathBuf::from(directorio)
                };
                ruta = base.join(ruta);
            }
            (!es_de_red(&ruta) && ruta.exists()).then_some(Destino::Archivo {
                ruta,
                linea: *linea,
                columna: *columna,
            })
        }
    }
}

/// Extensiones que se abren con el programa asociado. Es una lista de lo permitido porque la de
/// lo que ejecuta código (`.exe`, `.hta`, `.msc`, `.py`...) nunca estaría completa.
const ABRIBLES: [&str; 62] = [
    "txt", "md", "markdown", "rst", "adoc", "log", "csv", "tsv", "json", "jsonc", "jsonl", "toml",
    "yaml", "yml", "xml", "ini", "cfg", "conf", "lock", "diff", "patch", "sql", "rs", "go", "ts",
    "tsx", "jsx", "c", "h", "cpp", "hpp", "cs", "java", "kt", "swift", "css", "scss", "less",
    "vue", "svelte", "astro", "html", "htm", "pdf", "png", "jpg", "jpeg", "gif", "webp", "svg",
    "bmp", "ico", "avif", "mp3", "wav", "mp4", "webm", "mkv", "docx", "xlsx", "pptx", "odt",
];

/// El archivo es de un tipo que se puede abrir sin riesgo de que se ejecute.
fn es_abrible(ruta: &Path) -> bool {
    let Some(nombre) = ruta.file_name().map(|n| n.to_string_lossy()) else {
        return false;
    };
    // Windows ignora los puntos y espacios finales: `a.exe ` abre `a.exe`.
    let nombre = nombre.trim_end_matches(['.', ' ']);
    // `a.txt:b` es un flujo alternativo de NTFS, no un archivo de texto.
    !nombre.contains(':')
        && nombre
            .rsplit_once('.')
            .is_some_and(|(_, e)| ABRIBLES.contains(&e.to_lowercase().as_str()))
}

/// Muestra el archivo en el explorador del sistema, sin abrirlo.
pub fn mostrar_en_carpeta(ruta: &Path) -> Result<(), String> {
    if es_de_red(ruta) {
        return Err("Por seguridad no se abren rutas de red.".to_owned());
    }
    #[cfg(windows)]
    let resultado = {
        use std::os::windows::process::CommandExt;
        // El Explorador exige las comillas solo alrededor de la ruta, que en Windows no puede
        // contenerlas, y no entiende `/`.
        let texto = ruta.to_string_lossy().replace('/', "\\");
        Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{texto}\""))
            .spawn()
    };
    #[cfg(target_os = "macos")]
    let resultado = Command::new("open").arg("-R").arg(ruta).spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let resultado = Command::new("xdg-open")
        .arg(ruta.parent().unwrap_or(ruta))
        .spawn();
    resultado
        .map(|_| ())
        .map_err(|e| format!("No se pudo mostrar «{}»: {e}", ruta.display()))
}

/// Argumentos del editor del usuario: cada palabra de la plantilla, con `{archivo}`,
/// `{linea}` y `{columna}` ya sustituidos. No pasa por ningún shell.
pub fn argumentos_de_editor(
    plantilla: &str,
    ruta: &Path,
    linea: Option<u32>,
    columna: Option<u32>,
) -> Vec<String> {
    // Las comillas agrupan una ruta con espacios: "C:/Program Files/editor.exe" {archivo}
    let mut palabras: Vec<String> = Vec::new();
    let (mut entre_comillas, mut en_palabra) = (false, false);
    for c in plantilla.chars() {
        if c == '"' {
            entre_comillas = !entre_comillas;
            if !en_palabra {
                palabras.push(String::new());
            }
            en_palabra = true;
        } else if c.is_whitespace() && !entre_comillas {
            en_palabra = false;
        } else {
            if !en_palabra {
                palabras.push(String::new());
            }
            en_palabra = true;
            if let Some(palabra) = palabras.last_mut() {
                palabra.push(c);
            }
        }
    }
    if !palabras.is_empty() && !plantilla.contains("{archivo}") {
        palabras.push("{archivo}".to_owned());
    }
    palabras
        .into_iter()
        .map(|palabra| {
            palabra
                .replace("{linea}", &linea.unwrap_or(1).to_string())
                .replace("{columna}", &columna.unwrap_or(1).to_string())
                .replace("{archivo}", &ruta.to_string_lossy())
        })
        .collect()
}

/// Abre el enlace: las URLs en el navegador, los archivos en el editor configurado o, si no
/// hay, con el programa que el sistema asocie. Los tipos de archivo desconocidos solo se muestran
/// en su carpeta.
pub fn abrir(destino: &Destino, editor: &str) -> Result<(), String> {
    match destino {
        Destino::Url(url) => {
            if url.chars().any(char::is_control) {
                return Err("La dirección tiene caracteres no válidos.".to_owned());
            }
            abrir_con_el_sistema(url)
        }
        Destino::Archivo {
            ruta,
            linea,
            columna,
        } => {
            if es_de_red(ruta) {
                return Err("Por seguridad no se abren rutas de red.".to_owned());
            }
            if !editor.trim().is_empty() {
                let mut partes = argumentos_de_editor(editor, ruta, *linea, *columna).into_iter();
                let programa = partes.next().ok_or("El editor configurado está vacío.")?;
                // Un lanzador como `code.cmd` mostraría una consola; un editor de consola
                // como `vim` sí necesita la suya.
                let minuscula = programa.to_lowercase();
                let lanzador = minuscula.ends_with(".cmd") || minuscula.ends_with(".bat");
                return lanzar_editor(&programa, partes, lanzador);
            }
            // Una carpeta con extensión puede ser una aplicación (`.app` en macOS).
            let carpeta_comun = ruta.is_dir() && ruta.extension().is_none();
            if !carpeta_comun && !es_abrible(ruta) {
                return mostrar_en_carpeta(ruta);
            }
            abrir_con_el_sistema(&ruta.to_string_lossy())
        }
    }
}

fn lanzar_editor(
    programa: &str,
    argumentos: impl Iterator<Item = String>,
    sin_consola: bool,
) -> Result<(), String> {
    let mut orden = Command::new(programa);
    if sin_consola {
        crate::pty::sin_ventana(&mut orden);
    }
    orden
        .args(argumentos)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("No se pudo abrir el editor «{programa}»: {e}"))
}

/// Un editor de código instalado en el equipo.
#[derive(Clone)]
pub struct Editor {
    pub nombre: &'static str,
    programa: PathBuf,
    /// Lo que sigue al programa, como en la plantilla de Ajustes.
    argumentos: &'static str,
}

impl Editor {
    /// Como se guarda en Ajustes.
    pub fn comando(&self) -> String {
        let programa = self.programa.file_name().unwrap_or_default();
        format!("{} {}", programa.to_string_lossy(), self.argumentos)
    }

    /// El comando guardado abre este editor, sin nada que el usuario haya agregado.
    pub fn es_el_de(&self, comando: &str) -> bool {
        let limpio = comando.trim().replace(":{columna}", "");
        let Some((programa, argumentos)) = limpio.split_once(' ') else {
            return false;
        };
        let mismo = Path::new(programa).file_stem().is_some_and(|n| {
            self.programa
                .file_stem()
                .is_some_and(|suyo| suyo.eq_ignore_ascii_case(n))
        });
        mismo && argumentos.trim() == self.argumentos
    }
}

/// Editores con ventana propia que están en el PATH.
pub fn editores_instalados() -> Vec<Editor> {
    const CONOCIDOS: [(&str, &str, &str); 6] = [
        ("Zed", "zed", "{archivo}:{linea}"),
        ("VS Code", "code", "-g {archivo}:{linea}"),
        ("Cursor", "cursor", "-g {archivo}:{linea}"),
        ("Windsurf", "windsurf", "-g {archivo}:{linea}"),
        ("VSCodium", "codium", "-g {archivo}:{linea}"),
        ("Sublime Text", "subl", "{archivo}:{linea}"),
    ];
    let extensiones: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd"]
    } else {
        &[""]
    };
    let buscar = |(nombre, orden, argumentos)| {
        let programa = extensiones
            .iter()
            .find_map(|extension| crate::pty::buscar_en_path(&format!("{orden}{extension}")))?;
        Some(Editor {
            nombre,
            programa,
            argumentos,
        })
    };
    CONOCIDOS.into_iter().filter_map(buscar).collect()
}

/// Abre un archivo local en ese editor.
pub fn abrir_en(editor: &Editor, ruta: &Path, linea: Option<u32>) -> Result<(), String> {
    if es_de_red(ruta) {
        return Err("Por seguridad no se abren rutas de red.".to_owned());
    }
    let argumentos = argumentos_de_editor(editor.argumentos, ruta, linea, None);
    lanzar_editor(
        &editor.programa.to_string_lossy(),
        argumentos.into_iter(),
        true,
    )
}

fn abrir_con_el_sistema(objetivo: &str) -> Result<(), String> {
    let mut orden = if cfg!(windows) {
        let mut o = Command::new("rundll32");
        o.arg("url.dll,FileProtocolHandler");
        o
    } else if cfg!(target_os = "macos") {
        Command::new("open")
    } else {
        Command::new("xdg-open")
    };
    orden
        .arg(objetivo)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("No se pudo abrir «{objetivo}»: {e}"))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fila(texto: &str) -> Vec<char> {
        texto.chars().collect()
    }

    fn en(texto: &str, marca: &str) -> Option<Enlace> {
        let celdas = fila(texto);
        let columna = texto.find(marca).unwrap() + marca.chars().count() / 2;
        buscar(&celdas, columna)
    }

    #[test]
    fn detecta_urls_y_recorta_la_puntuacion() {
        let e = en("ver https://ejemplo.com/a?b=1&c=2. fin", "ejemplo").unwrap();
        assert_eq!(
            e.objetivo,
            Objetivo::Url("https://ejemplo.com/a?b=1&c=2".to_owned())
        );
        assert_eq!((e.inicio, e.fin), (4, 33));
        assert!(en("ver http://", "http").is_none());
    }

    #[test]
    fn detecta_rutas_con_linea_y_columna() {
        let e = en("  --> src/main.rs:12:5", "main").unwrap();
        assert_eq!(
            e.objetivo,
            Objetivo::Ruta {
                texto: "src/main.rs".to_owned(),
                linea: Some(12),
                columna: Some(5)
            }
        );
        let e = en("error en app.py:7: algo", "app").unwrap();
        assert_eq!(
            e.objetivo,
            Objetivo::Ruta {
                texto: "app.py".to_owned(),
                linea: Some(7),
                columna: None
            }
        );
    }

    #[test]
    fn la_unidad_de_windows_no_es_una_linea() {
        let e = en(r"abre C:\proyectos\a.txt ya", "proyectos").unwrap();
        assert_eq!(
            e.objetivo,
            Objetivo::Ruta {
                texto: r"C:\proyectos\a.txt".to_owned(),
                linea: None,
                columna: None
            }
        );
    }

    #[test]
    fn ignora_palabras_sueltas_y_respeta_los_delimitadores() {
        assert!(en("hola mundo", "hola").is_none());
        let e = en("File \"lib/util.py\", line 3", "util").unwrap();
        assert_eq!((e.inicio, e.fin), (6, 17));
        assert!(
            buscar(&fila("a  b"), 1).is_none(),
            "un espacio no es enlace"
        );
    }

    #[test]
    fn las_palabras_con_tilde_no_cortan_una_letra() {
        for palabra in ["operación", "ñandúes", "áéíóúáéíóú", "aplicación"] {
            assert!(buscar(&fila(palabra), 2).is_none(), "{palabra}");
        }
        let e = buscar(&fila("sesión/operación.rs"), 2).unwrap();
        assert_eq!((e.inicio, e.fin), (0, 19));
    }

    #[test]
    fn los_caracteres_anchos_no_rompen_las_columnas() {
        let celdas = ['介', '\0', ' ', 'a', '/', 'b', '.', 'r', 's'];
        let e = buscar(&celdas, 5).unwrap();
        assert_eq!((e.inicio, e.fin), (3, 9));
    }

    #[test]
    fn las_rutas_se_resuelven_solo_si_existen() {
        let carpeta = std::env::temp_dir();
        let archivo = carpeta.join("krust_enlace_prueba.txt");
        std::fs::write(&archivo, "x").unwrap();
        let existe = Objetivo::Ruta {
            texto: "krust_enlace_prueba.txt".to_owned(),
            linea: Some(2),
            columna: None,
        };
        let destino = resolver(&existe, &carpeta.to_string_lossy()).unwrap();
        assert_eq!(
            destino,
            Destino::Archivo {
                ruta: archivo.clone(),
                linea: Some(2),
                columna: None
            }
        );
        let no_existe = Objetivo::Ruta {
            texto: "no_existe_jamas.txt".to_owned(),
            linea: None,
            columna: None,
        };
        assert!(resolver(&no_existe, &carpeta.to_string_lossy()).is_none());
        std::fs::remove_file(archivo).ok();
    }

    #[test]
    #[cfg(windows)]
    fn las_rutas_de_red_se_descartan_sin_comprobarlas() {
        for ruta in [
            r"\\equipo\c$",
            "//equipo/c$",
            r"\/equipo\c$",
            r"\\?\UNC\equipo\c$",
            r"\??\UNC\equipo\c$",
        ] {
            assert!(es_de_red(Path::new(ruta)), "{ruta}");
        }
        assert!(!es_de_red(Path::new(r"C:\Windows")));
        assert!(!es_de_red(Path::new(r"\Windows")));

        // `\\localhost\c$` existe en Windows: si se comprobara, estos casos darían un destino.
        let ruta = |texto: &str| Objetivo::Ruta {
            texto: texto.to_owned(),
            linea: None,
            columna: None,
        };
        assert!(resolver(&ruta(r"\\localhost\c$\Windows"), r"C:\").is_none());
        assert!(resolver(&ruta("Windows"), r"\\localhost\c$").is_none());
        assert!(resolver(&ruta(r"~/\\localhost\c$\Windows"), r"C:\").is_none());
        assert!(resolver(&ruta("Windows"), r"C:\").is_some());
    }

    #[cfg(windows)]
    #[test]
    fn un_enlace_simbolico_hacia_la_red_cuenta_como_red() {
        let leer = |parte: &Path| {
            let destino = match parte.to_str()? {
                r"C:\a\red" => r"\\?\UNC\equipo\c$",
                r"C:\a\red2" => r"\\equipo\c$",
                r"C:\a\raiz" => r"\\?\GLOBALROOT\Device\Mup\equipo\c$",
                r"C:\a\global" => r"\\?\Global\UNC\equipo\c$",
                r"C:\a\doble" => r"b\..\red",
                r"C:\a\local" => r"\\?\D:\datos",
                r"C:\a\ciclo" => "ciclo",
                r"C:\a\ilegible" => return Some(None),
                _ => return None,
            };
            Some(Some(PathBuf::from(destino)))
        };
        for ruta in [
            "red",
            r"red\x.txt",
            "red2",
            "raiz",
            "global",
            r"doble\x",
            "ciclo",
            "ilegible",
        ] {
            assert!(
                enlaza_a_la_red(&Path::new(r"C:\a").join(ruta), leer),
                "{ruta}"
            );
        }
        for ruta in ["nota.txt", r"local\x.txt", r"local\..\y"] {
            assert!(
                !enlaza_a_la_red(&Path::new(r"C:\a").join(ruta), leer),
                "{ruta}"
            );
        }
    }

    #[test]
    fn la_plantilla_admite_comillas_y_no_olvida_el_archivo() {
        let ruta = Path::new("a b.rs");
        assert_eq!(
            argumentos_de_editor(r#""C:/Mis programas/ed.exe" -n"#, ruta, None, None),
            ["C:/Mis programas/ed.exe", "-n", "a b.rs"]
        );
        assert!(argumentos_de_editor("  ", ruta, None, None).is_empty());
    }

    #[test]
    fn solo_se_abren_tipos_conocidos() {
        for nombre in [
            "LEEME.md",
            "src/main.rs",
            "Foto.PNG",
            "nota.txt ",
            "a.b.json",
        ] {
            assert!(es_abrible(Path::new(nombre)), "{nombre}");
        }
        for nombre in [
            "a.exe",
            "a.exe ",
            "a.exe.",
            "a.exe. .",
            "a.hta",
            "a.txt.lnk",
            "a.py",
            "a.exe:b.txt",
            "a.cmd::$DATA",
            "Makefile",
            "..",
        ] {
            assert!(!es_abrible(Path::new(nombre)), "{nombre}");
        }
    }

    #[test]
    fn la_plantilla_del_editor_se_sustituye_palabra_por_palabra() {
        let args = argumentos_de_editor(
            "code.cmd -g {archivo}:{linea}:{columna}",
            Path::new("a b.rs"),
            Some(9),
            None,
        );
        assert_eq!(args, ["code.cmd", "-g", "a b.rs:9:1"]);
    }
}
