//! Busca versiones nuevas en GitHub, las descarga y abre su instalador.
//!
//! No se descarga nada sin que el usuario lo pida, y el instalador solo se ejecuta si está firmado
//! con la llave de Krust. La red la usa `curl`, que Windows y macOS ya traen: así Krust no carga con
//! una biblioteca de red.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui;
use minisign_verify::{PublicKey, Signature};

use crate::configuracion::Configuracion;

/// Repositorio donde se publican las versiones.
const REPOSITORIO: &str = "https://github.com/pipodev06/krust";

/// Llave pública con la que se comprueban los instaladores (una línea en base64). Sin ella Krust solo
/// avisa y abre la página de la versión.
const LLAVE: &str = include_str!("../instalador/llave-publica.txt");

/// Cada cuánto se busca sin que nadie lo pida.
const PAUSA: Duration = Duration::from_secs(24 * 60 * 60);

/// El instalador pesa unos 6 MB: algo mucho mayor no es de Krust.
const MAX_BYTES: &str = "104857600";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Version(u32, u32, u32);

impl Version {
    pub fn actual() -> Self {
        Self::leer(env!("CARGO_PKG_VERSION")).unwrap_or(Self(0, 0, 0))
    }

    /// Lee `1.2.3` o `v1.2.3`. No admite versiones preliminares.
    fn leer(texto: &str) -> Option<Self> {
        let texto = texto.strip_prefix('v').unwrap_or(texto);
        let mut partes = texto.split('.').map(|p| {
            let cifras = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
            cifras.then(|| p.parse::<u32>().ok()).flatten()
        });
        let version = Self(partes.next()??, partes.next()??, partes.next()??);
        partes.next().is_none().then_some(version)
    }

    fn instalador(self) -> String {
        format!("krust-{self}-instalador.exe")
    }

    /// Página con las novedades de la versión.
    pub fn pagina(self) -> String {
        format!("{REPOSITORIO}/releases/tag/v{self}")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Estado {
    SinBuscar,
    Buscando,
    AlDia,
    /// No se pudo buscar.
    Fallo(String),
    /// Hay una nueva. Con texto, el intento de descargarla o instalarla que falló.
    Disponible(Version, Option<String>),
    Descargando(Version),
    /// Descargada y comprobada. Con texto, el intento de instalarla que falló.
    Lista(Version, PathBuf, Option<String>),
}

impl Estado {
    /// Se puede buscar sin interrumpir nada.
    fn libre(&self) -> bool {
        !matches!(self, Self::Buscando | Self::Descargando(_))
    }

    /// Lo que se ofrece de esa versión: descargarla o, si ya se descargó antes, instalarla.
    fn de(version: Version) -> Self {
        match descargada(version) {
            Some(ruta) => Self::Lista(version, ruta, None),
            None => Self::Disponible(version, None),
        }
    }
}

struct Buscador {
    estado: Estado,
    /// Próxima búsqueda sin que nadie la pida; `None` si aún no se miró cuándo fue la última.
    siguiente: Option<Instant>,
}

/// Lo comparten todas las ventanas.
static BUSCADOR: Mutex<Buscador> = Mutex::new(Buscador {
    estado: Estado::SinBuscar,
    siguiente: None,
});

fn buscador() -> MutexGuard<'static, Buscador> {
    BUSCADOR.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn estado() -> Estado {
    buscador().estado.clone()
}

fn cambiar(ctx: &egui::Context, ventana: egui::ViewportId, estado: Estado) {
    buscador().estado = estado;
    ctx.request_repaint_of(ventana);
}

/// Busca una vez al día. Se llama en cada cuadro: casi siempre no hace nada.
pub fn revisar(ctx: &egui::Context) {
    let mut b = buscador();
    let ahora = Instant::now();
    let siguiente = match b.siguiente {
        Some(siguiente) => siguiente,
        None => {
            let (hace, encontrada) = leer_registro();
            let encontrada = encontrada.filter(|v| *v > Version::actual());
            if let Some(version) = encontrada {
                b.estado = Estado::Disponible(version, None);
            }
            // Comprobar la firma lee todo el instalador: no debe retrasar el arranque.
            let (ctx, ventana) = (ctx.clone(), ctx.viewport_id());
            std::thread::spawn(move || match encontrada.map(Estado::de) {
                Some(lista @ Estado::Lista(..)) => {
                    let mut b = buscador();
                    if matches!(b.estado, Estado::Disponible(..)) {
                        b.estado = lista;
                        drop(b);
                        ctx.request_repaint_of(ventana);
                    }
                }
                Some(_) => {}
                // Ya se instaló: su instalador sobra.
                None => {
                    if let Some(carpeta) = carpeta_de_descarga() {
                        let _ = std::fs::remove_dir_all(carpeta);
                    }
                }
            });
            let siguiente = ahora + PAUSA.saturating_sub(hace);
            b.siguiente = Some(siguiente);
            siguiente
        }
    };
    if ahora < siguiente || !b.estado.libre() {
        return;
    }
    b.siguiente = Some(ahora + PAUSA);
    drop(b);
    let (ctx, ventana) = (ctx.clone(), ctx.viewport_id());
    std::thread::spawn(move || {
        // Sin conexión no se molesta: se intentará mañana.
        if let Ok(Some(version)) = buscar() {
            let nuevo = Estado::de(version);
            // Mientras tanto pudo empezar una descarga a mano.
            if estado().libre() {
                cambiar(&ctx, ventana, nuevo);
            }
        }
    });
}

/// Busca ahora porque el usuario lo pidió.
pub fn buscar_ahora(ctx: &egui::Context) {
    let (ctx, ventana) = (ctx.clone(), ctx.viewport_id());
    cambiar(&ctx, ventana, Estado::Buscando);
    std::thread::spawn(move || {
        let estado = match buscar() {
            Ok(Some(version)) => Estado::de(version),
            Ok(None) => Estado::AlDia,
            Err(error) => Estado::Fallo(error),
        };
        cambiar(&ctx, ventana, estado);
    });
}

/// Descarga el instalador y comprueba su firma.
pub fn descargar(ctx: &egui::Context, version: Version) {
    let (ctx, ventana) = (ctx.clone(), ctx.viewport_id());
    cambiar(&ctx, ventana, Estado::Descargando(version));
    std::thread::spawn(move || {
        let estado = match traer(version) {
            Ok(ruta) => Estado::Lista(version, ruta, None),
            Err(error) => Estado::Disponible(version, Some(error)),
        };
        cambiar(&ctx, ventana, estado);
    });
}

/// Anota que no se pudo instalar. Lo descargado se conserva para volver a intentarlo.
pub fn anotar_fallo(error: String) {
    if let Estado::Disponible(_, fallo) | Estado::Lista(_, _, fallo) = &mut buscador().estado {
        *fallo = Some(error);
    }
}

/// Krust puede actualizarse solo: es Windows, se instaló con su instalador y hay llave para
/// comprobar el nuevo.
pub fn puede_instalar() -> bool {
    cfg!(windows)
        && !LLAVE.trim().is_empty()
        && std::env::current_exe().is_ok_and(|exe| exe.with_file_name("unins000.exe").is_file())
}

/// Abre el instalador descargado. Krust debe estar cerrándose: el instalador lo reemplaza y lo vuelve
/// a abrir.
pub fn ejecutar(version: Version, ruta: &Path) -> Result<(), String> {
    // Se comprueba otra vez: pudo cambiar desde la descarga.
    comprobar(LLAVE, version, ruta)?;
    Command::new(ruta)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/ABRIR=1"])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("No se pudo abrir el instalador: {e}"))
}

/// Versión publicada más reciente, si es mayor que esta.
fn buscar() -> Result<Option<Version>, String> {
    let nulo = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let direccion = format!("{REPOSITORIO}/releases/latest");
    // GitHub contesta con la dirección de la última versión: no hace falta su API.
    let respuesta = curl(&[
        "--head",
        "--max-time",
        "20",
        "--output",
        nulo,
        "--write-out",
        "%{http_code} %{redirect_url}",
        &direccion,
    ])?;
    let encontrada = leer_respuesta(&respuesta)?.filter(|v| *v > Version::actual());
    anotar(encontrada);
    Ok(encontrada)
}

fn leer_respuesta(texto: &str) -> Result<Option<Version>, String> {
    let (codigo, destino) = texto.trim().split_once(' ').unwrap_or((texto.trim(), ""));
    match codigo {
        // Con versiones publicadas lleva a la última; sin ellas, a la lista vacía.
        "301" | "302" => Ok(destino
            .strip_prefix(REPOSITORIO)
            .and_then(|r| r.strip_prefix("/releases/tag/"))
            .and_then(Version::leer)),
        "404" => Ok(None),
        _ => Err(format!("GitHub contestó con el código {codigo}.")),
    }
}

fn carpeta_de_descarga() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("krust").join("actualizacion"))
}

/// Instalador de esa versión que ya se descargó, si sigue completo y con su firma.
fn descargada(version: Version) -> Option<PathBuf> {
    let ruta = carpeta_de_descarga()?.join(version.instalador());
    (puede_instalar() && comprobar(LLAVE, version, &ruta).is_ok()).then_some(ruta)
}

fn traer(version: Version) -> Result<PathBuf, String> {
    if let Some(ruta) = descargada(version) {
        return Ok(ruta);
    }
    let carpeta = carpeta_de_descarga().ok_or("No se encontró dónde guardar la descarga.")?;
    // Lo que quedó de una actualización anterior.
    let _ = std::fs::remove_dir_all(&carpeta);
    std::fs::create_dir_all(&carpeta)
        .map_err(|e| format!("No se pudo crear la carpeta de la descarga: {e}"))?;
    let ruta = carpeta.join(version.instalador());
    for (sufijo, destino) in [("", ruta.clone()), (".minisig", ruta_de_firma(&ruta))] {
        let direccion = format!(
            "{REPOSITORIO}/releases/download/v{version}/{}{sufijo}",
            version.instalador()
        );
        curl(&[
            "--fail",
            "--location",
            "--max-time",
            "900",
            "--max-filesize",
            MAX_BYTES,
            "--output",
            &destino.to_string_lossy(),
            &direccion,
        ])?;
    }
    if let Err(error) = comprobar(LLAVE, version, &ruta) {
        let _ = std::fs::remove_dir_all(&carpeta);
        return Err(error);
    }
    Ok(ruta)
}

fn ruta_de_firma(ruta: &Path) -> PathBuf {
    let mut firma = ruta.as_os_str().to_owned();
    firma.push(".minisig");
    firma.into()
}

/// El instalador lo firmó Krust y es el de esa versión. El nombre va dentro de la firma: sin mirarlo,
/// se podría ofrecer uno antiguo, también firmado, como si fuera nuevo.
fn comprobar(llave: &str, version: Version, ruta: &Path) -> Result<(), String> {
    let error = |que: &str| format!("La descarga no se instaló: {que}.");
    let llave = PublicKey::from_base64(llave.trim())
        .map_err(|_| error("falta la llave para comprobar su firma"))?;
    let datos = std::fs::read(ruta).map_err(|e| error(&format!("no se pudo leer ({e})")))?;
    let firma =
        Signature::from_file(ruta_de_firma(ruta)).map_err(|_| error("no trae una firma válida"))?;
    llave
        .verify(&datos, &firma, false)
        .map_err(|_| error("su firma no es de Krust"))?;
    if firma.trusted_comment() != version.instalador() {
        return Err(error("la firma es de otra versión"));
    }
    Ok(())
}

/// Ejecuta `curl` solo con HTTPS y sin la configuración que tenga el usuario para él.
fn curl(argumentos: &[&str]) -> Result<String, String> {
    // En Windows, el del sistema: así no se ejecuta otro que esté antes en el PATH.
    let programa = match std::env::var_os("SystemRoot") {
        Some(raiz) if cfg!(windows) => Path::new(&raiz).join("System32").join("curl.exe"),
        _ => PathBuf::from("curl"),
    };
    let mut orden = Command::new(programa);
    crate::pty::sin_ventana(&mut orden);
    let salida = orden
        .args(["--disable", "--silent", "--show-error"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["--connect-timeout", "10", "--user-agent", "krust"])
        .args(argumentos)
        .output()
        .map_err(|e| format!("No se pudo usar curl: {e}"))?;
    if !salida.status.success() {
        // 22: contestó, pero con un error (`--fail`).
        if salida.status.code() == Some(22) {
            return Err("GitHub no entregó la descarga. Inténtalo más tarde.".to_owned());
        }
        let detalle = String::from_utf8_lossy(&salida.stderr);
        let detalle = detalle.lines().next().unwrap_or_default().trim();
        return Err(format!("No se pudo conectar con GitHub. {detalle}"));
    }
    Ok(String::from_utf8_lossy(&salida.stdout).into_owned())
}

/// Archivo con la fecha de la última búsqueda y la versión que encontró, junto a `config.toml`.
fn ruta_de_registro() -> Option<PathBuf> {
    Some(Configuracion::ruta()?.with_file_name("actualizaciones.txt"))
}

fn ahora_en_segundos() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Hace cuánto se buscó y qué se encontró.
fn leer_registro() -> (Duration, Option<Version>) {
    let texto = ruta_de_registro()
        .and_then(|r| std::fs::read_to_string(r).ok())
        .unwrap_or_default();
    let mut partes = texto.split_whitespace();
    let cuando = partes.next().and_then(|t| t.parse().ok()).unwrap_or(0u64);
    // Una fecha futura (se cambió el reloj) no debe aplazar la búsqueda.
    let hace = ahora_en_segundos()
        .checked_sub(cuando)
        .map_or(PAUSA, Duration::from_secs);
    (hace, partes.next().and_then(Version::leer))
}

fn anotar(version: Option<Version>) {
    if let Some(ruta) = ruta_de_registro() {
        let version = version.map(|v| v.to_string()).unwrap_or_default();
        // Si no se puede escribir, se buscará otra vez al abrir.
        let _ = std::fs::write(ruta, format!("{} {version}\n", ahora_en_segundos()));
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn compara_versiones_por_numero() {
        let v = |t| Version::leer(t);
        assert!(v("v0.10.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("0.99.99"));
        for mala in [
            "",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "1.2.3-beta",
            "1.+2.3",
            "../1.2.3",
        ] {
            assert_eq!(v(mala), None, "{mala}");
        }
    }

    #[test]
    fn solo_acepta_la_direccion_de_su_repositorio() {
        let leer = |t: &str| leer_respuesta(t);
        let buena = format!("302 {REPOSITORIO}/releases/tag/v0.2.0");
        assert_eq!(leer(&buena), Ok(Some(Version(0, 2, 0))));
        assert_eq!(leer(&format!("302 {REPOSITORIO}/releases")), Ok(None));
        assert_eq!(leer("404 "), Ok(None));
        let ajena = "302 https://github.com/otro/krust/releases/tag/v9.0.0";
        assert_eq!(leer(ajena), Ok(None));
        assert!(leer("503 ").is_err());
    }

    /// Firmas hechas con una llave de prueba.
    #[test]
    fn solo_pasa_un_instalador_firmado_de_esa_version() {
        const LLAVE_DE_PRUEBA: &str = include_str!("../recursos/pruebas/llave-publica.txt");
        let firma = include_str!("../recursos/pruebas/firma.minisig");
        let carpeta = std::env::temp_dir().join(format!("krust_firma_{}", std::process::id()));
        std::fs::create_dir_all(&carpeta).unwrap();
        let ruta = carpeta.join("instalador.exe");
        std::fs::write(&ruta, "instalador de prueba").unwrap();
        let ver = |llave, version| comprobar(llave, version, &ruta);

        assert!(ver(LLAVE_DE_PRUEBA, Version(0, 2, 0)).is_err(), "sin firma");
        std::fs::write(ruta_de_firma(&ruta), firma).unwrap();
        assert_eq!(ver(LLAVE_DE_PRUEBA, Version(0, 2, 0)), Ok(()));
        assert!(
            ver(LLAVE_DE_PRUEBA, Version(0, 3, 0)).is_err(),
            "otra versión"
        );
        assert!(ver("", Version(0, 2, 0)).is_err(), "sin llave");
        std::fs::write(&ruta, "instalador cambiado").unwrap();
        assert!(ver(LLAVE_DE_PRUEBA, Version(0, 2, 0)).is_err(), "alterado");
        std::fs::remove_dir_all(carpeta).ok();
    }
}
