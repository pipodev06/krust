//! Archivos de un servidor por SSH: listar carpetas, bajar y subir. Cada operación entra en una
//! conexión aparte, así que solo sirve si se entra sin escribir nada.
//!
//! Las rutas viajan por la entrada del guion, nunca en la orden: ningún shell las interpreta.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use super::envio::Destino;

/// Elementos de una carpeta que se listan.
const MAXIMO: usize = 2000;
/// Lo que el servidor puede decir antes de contestar, como el saludo de un `.bashrc`.
const MAX_SALUDO: u64 = 64 * 1024;
/// Lo que ocupa como mucho una carpeta listada.
const MAX_LISTA: u64 = 4 * 1024 * 1024;

const PREFIJO: &str = "krust-remoto-";

/// Empieza lo que contesta un guion.
const DATOS: &str = "KRUST-DATOS:";
const FALLO: &str = "KRUST-FALLO:";

// Van entre comillas simples, así que no pueden llevar ninguna. Solo usan lo que hay en Linux, macOS
// y BusyBox.
const LISTAR: &str = r#"
IFS= read -r p
cd "${p:-$HOME}" 2>/dev/null && [ -r . ] || { echo KRUST-FALLO:carpeta; exit 1; }
echo "KRUST-DATOS:$(pwd)"
n=0
for f in * .*; do
  case "$f" in .|..) continue;; esac
  if [ -d "$f" ]; then t=d; elif [ -e "$f" ] || [ -L "$f" ]; then t=f; else continue; fi
  n=$((n+1))
  [ "$n" -gt 2000 ] || printf "%s%s\0" "$t" "$f"
done
printf "n%s\0" "$n"
"#;

const BAJAR: &str = r#"
IFS= read -r f
[ -f "$f" ] || { echo KRUST-FALLO:archivo; exit 1; }
[ -r "$f" ] || { echo KRUST-FALLO:permiso; exit 1; }
n=$(($(wc -c < "$f")))
echo "KRUST-DATOS:$n"
if [ "$n" -gt 0 ]; then exec head -c "$n" "$f"; else exec cat "$f"; fi
"#;

/// Lo recibido se junta aparte y se copia encima al final: si se corta, el archivo no cambia; y
/// conserva sus permisos y, si es un enlace, sigue siéndolo.
const SUBIR: &str = r#"
IFS= read -r f; IFS= read -r m; IFS= read -r n
falla() { echo "KRUST-FALLO:$1"; exit 1; }
if [ -d "$f" ]; then falla es-carpeta; fi
if [ "$m" = nuevo ]; then if [ -e "$f" ] || [ -L "$f" ]; then falla existe; fi; fi
if [ -e "$f" ]; then [ -w "$f" ] || falla permiso; else [ -w "$(dirname "$f")" ] || falla permiso; fi
t=$(mktemp) || falla espacio
trap "exit 1" HUP INT TERM
trap "rm -f \"$t\"" EXIT
cat > "$t"
[ "$(($(wc -c < "$t")))" -eq "$n" ] || falla espacio
case "$m" in nuevo|reemplazar) ;; *) [ "$(cksum < "$f" 2>/dev/null)" = "$m" ] || falla cambio;; esac
trap "" HUP
if cat "$t" > "$f" && [ "$(($(wc -c < "$f")))" -eq "$n" ]; then echo "KRUST-DATOS:$n"; exit 0; fi
trap "" EXIT
echo "KRUST-FALLO:a-medias $t"
exit 1
"#;

/// Cuánto se lleva pasado. Lo comparten la ventana y el hilo que lo pasa.
#[derive(Default)]
pub struct Avance {
    pub bytes: AtomicU64,
    /// Cero mientras no se sabe.
    pub total: AtomicU64,
    pub cancelado: AtomicBool,
}

/// Un archivo de un servidor.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Archivo {
    pub servidor: Destino,
    /// Absoluta, con `/`.
    pub ruta: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entrada {
    pub nombre: String,
    pub es_carpeta: bool,
}

#[derive(Debug)]
pub struct Lista {
    /// La carpeta, ya resuelta.
    pub ruta: String,
    pub entradas: Vec<Entrada>,
    /// Cuántos elementos no caben en la lista.
    pub fuera: usize,
}

/// Qué hacer si el archivo ya está en el servidor.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SiExiste {
    Avisar,
    Reemplazar,
    /// Solo si sigue como se bajó: su `suma`.
    SiSigueIgual(String),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Fallo {
    Existe,
    /// Cambió o se borró desde que se bajó.
    Cambio,
    Otro(String),
}

impl Fallo {
    pub fn texto(self) -> String {
        match self {
            Self::Existe => "Ya existe un archivo con ese nombre.".to_owned(),
            Self::Cambio => "Cambió en el servidor.".to_owned(),
            Self::Otro(texto) => texto,
        }
    }
}

/// Lo que contestó el servidor.
struct Respuesta<T> {
    dato: Option<T>,
    /// Lo que dijo el guion al fallar.
    fallo: Option<String>,
}

/// Lanza el guion y le pasa `cabecera` y `datos`; `leer` recibe la primera línea y lo que sigue.
fn pedir<T>(
    servidor: &Destino,
    guion: &str,
    cabecera: &str,
    mut datos: Option<&mut (dyn Read + Send)>,
    avance: &Avance,
    leer: impl FnOnce(&str, &mut dyn BufRead) -> Result<T, String>,
) -> Result<Respuesta<T>, String> {
    let no_se_pudo = |e: std::io::Error| format!("No se pudo ejecutar ssh: {e}");
    let mut proceso = servidor
        .orden(&format!("exec sh -c '{guion}'"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(no_se_pudo)?;
    let (entrada, salida, errores) = (
        proceso.stdin.take(),
        proceso.stdout.take(),
        proceso.stderr.take(),
    );
    let proceso = Mutex::new(proceso);
    let terminado = AtomicBool::new(false);
    let cancelado = || avance.cancelado.load(Ordering::Relaxed);
    let detener = || {
        let mut proceso = proceso.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = proceso.kill();
    };
    let (respuesta, error, estado) = std::thread::scope(|hilos| {
        hilos.spawn(|| {
            let Some(mut entrada) = entrada else { return };
            if entrada.write_all(cabecera.as_bytes()).is_err() {
                return;
            }
            let Some(datos) = datos.as_mut() else { return };
            let mut trozo = vec![0; 64 * 1024];
            // Si algo falla o se cancela, al servidor le faltan datos y no toca el archivo.
            while !cancelado()
                && let Ok(leidos @ 1..) = datos.read(&mut trozo)
                && entrada.write_all(&trozo[..leidos]).is_ok()
            {
                avance.bytes.fetch_add(leidos as u64, Ordering::Relaxed);
            }
        });
        let errores = hilos.spawn(|| {
            let mut texto = Vec::new();
            if let Some(errores) = errores {
                let _ = errores.take(MAX_SALUDO).read_to_end(&mut texto);
            }
            String::from_utf8_lossy(&texto).into_owned()
        });
        hilos.spawn(|| {
            while !terminado.load(Ordering::Relaxed) {
                if cancelado() {
                    return detener();
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let respuesta = match salida {
            Some(salida) => interpretar(&mut BufReader::new(salida), leer),
            None => Err("ssh no contestó.".to_owned()),
        };
        // Con un error propio, como el disco lleno, no hace falta el resto.
        if respuesta.is_err() {
            detener();
        }
        let error = errores.join().unwrap_or_default();
        terminado.store(true, Ordering::Relaxed);
        let mut proceso = proceso.lock().unwrap_or_else(PoisonError::into_inner);
        (respuesta, error, proceso.wait())
    });
    if cancelado() {
        return Err("Cancelado.".to_owned());
    }
    let respuesta = respuesta?;
    if respuesta.dato.is_none() && respuesta.fallo.is_none() {
        return Err(servidor.explicar(&error, estado.map_err(no_se_pudo)?.code()));
    }
    Ok(respuesta)
}

/// Salta lo que el servidor diga antes de contestar.
fn interpretar<T>(
    salida: &mut dyn BufRead,
    leer: impl FnOnce(&str, &mut dyn BufRead) -> Result<T, String>,
) -> Result<Respuesta<T>, String> {
    let mut saltado = 0;
    let mut linea = Vec::new();
    while saltado < MAX_SALUDO {
        linea.clear();
        let leidos = (&mut *salida)
            .take(MAX_SALUDO)
            .read_until(b'\n', &mut linea)
            .unwrap_or(0);
        if leidos == 0 {
            break;
        }
        saltado += leidos as u64;
        let texto = String::from_utf8_lossy(&linea);
        let texto = texto.trim_end_matches(['\n', '\r']);
        if let Some(fallo) = texto.strip_prefix(FALLO) {
            return Ok(Respuesta {
                dato: None,
                fallo: Some(fallo.to_owned()),
            });
        }
        if let Some(primera) = texto.strip_prefix(DATOS) {
            return Ok(Respuesta {
                dato: Some(leer(primera, salida)?),
                fallo: None,
            });
        }
    }
    Ok(Respuesta {
        dato: None,
        fallo: None,
    })
}

/// Una ruta con saltos de línea no se puede pasar al guion.
fn comprobar(ruta: &str) -> Result<(), String> {
    if ruta.contains(['\n', '\r', '\0']) {
        Err("El nombre lleva signos que no se pueden usar.".to_owned())
    } else {
        Ok(())
    }
}

/// Lo que hay en una carpeta; vacía, la personal. Primero las carpetas, y cada grupo por nombre.
pub fn listar(servidor: &Destino, carpeta: &str) -> Result<Lista, String> {
    comprobar(carpeta)?;
    let respuesta = pedir(
        servidor,
        LISTAR,
        &format!("{carpeta}\n"),
        None,
        &Avance::default(),
        |ruta, resto| {
            let mut bytes = Vec::new();
            resto
                .take(MAX_LISTA)
                .read_to_end(&mut bytes)
                .map_err(|e| format!("Se cortó la conexión: {e}"))?;
            leer_lista(ruta, &bytes).ok_or_else(|| "La lista llegó incompleta.".to_owned())
        },
    )?;
    respuesta
        .dato
        .ok_or_else(|| "No existe o no tienes permiso para verla.".to_owned())
}

fn leer_lista(ruta: &str, bytes: &[u8]) -> Option<Lista> {
    let mut partes: Vec<&[u8]> = bytes.split(|b| *b == 0).collect();
    // Tras el último cero no queda nada; antes va la cuenta, que dice que llegó entera.
    partes.pop();
    let total: usize = std::str::from_utf8(partes.pop()?.strip_prefix(b"n")?)
        .ok()?
        .parse()
        .ok()?;
    if partes.len() != total.min(MAXIMO) {
        return None;
    }
    let mut entradas: Vec<Entrada> = partes
        .iter()
        .filter_map(|parte| {
            let (tipo, nombre) = parte.split_first()?;
            Some(Entrada {
                nombre: String::from_utf8_lossy(nombre).into_owned(),
                es_carpeta: *tipo == b'd',
            })
        })
        .collect();
    entradas.sort_by_cached_key(|e| (!e.es_carpeta, e.nombre.to_lowercase()));
    Some(Lista {
        ruta: ruta.to_owned(),
        entradas,
        fuera: total.saturating_sub(MAXIMO),
    })
}

impl Archivo {
    pub fn nombre(&self) -> &str {
        self.ruta.rsplit('/').next().unwrap_or_default()
    }

    pub fn carpeta(&self) -> &str {
        superior(&self.ruta).unwrap_or("/")
    }

    /// Copia el archivo en `local`, que se reemplaza. Más grande que `maximo`, no se baja.
    pub fn bajar(&self, local: &Path, maximo: Option<u64>, avance: &Avance) -> Result<(), String> {
        comprobar(&self.ruta)?;
        let respuesta = pedir(
            &self.servidor,
            BAJAR,
            &format!("{}\n", self.ruta),
            None,
            avance,
            |tamano, resto| {
                let tamano: u64 = tamano.parse().map_err(|_| "No se entendió la respuesta.")?;
                let maximo = maximo.unwrap_or(u64::MAX);
                let pesa = || format!("Pesa más de {} MB.", maximo / 1024 / 1024);
                if tamano > maximo {
                    return Err(pesa());
                }
                avance.total.store(tamano, Ordering::Relaxed);
                let no_se_guarda = |e| format!("No se pudo guardar en este equipo: {e}");
                let mut destino = std::fs::File::create(local).map_err(no_se_guarda)?;
                let mut trozo = vec![0; 64 * 1024];
                let mut van = 0;
                loop {
                    let leidos = match resto.read(&mut trozo) {
                        Ok(0) => break,
                        Ok(leidos) => leidos,
                        Err(e) => return Err(format!("Se cortó la conexión: {e}")),
                    };
                    destino.write_all(&trozo[..leidos]).map_err(no_se_guarda)?;
                    van += leidos as u64;
                    if van > maximo {
                        return Err(pesa());
                    }
                    avance.bytes.store(van, Ordering::Relaxed);
                }
                // Los de `/proc` dicen que miden cero.
                if tamano > 0 && van != tamano {
                    return Err("Llegó incompleto.".to_owned());
                }
                Ok(())
            },
        )?;
        respuesta.dato.ok_or_else(|| {
            match respuesta.fallo.as_deref() {
                Some("permiso") => "No tienes permiso para leerlo.",
                _ => "Ya no existe, o no es un archivo.",
            }
            .to_owned()
        })
    }

    /// Copia `local` en el servidor.
    pub fn subir(&self, local: &Path, si_existe: &SiExiste, avance: &Avance) -> Result<(), Fallo> {
        comprobar(&self.ruta).map_err(Fallo::Otro)?;
        let no_se_lee = |e| Fallo::Otro(format!("No se pudo leer {}: {e}", local.display()));
        let mut origen = std::fs::File::open(local).map_err(no_se_lee)?;
        let datos = origen.metadata().map_err(no_se_lee)?;
        if !datos.is_file() {
            return Err(Fallo::Otro("Solo se pueden subir archivos.".to_owned()));
        }
        avance.total.store(datos.len(), Ordering::Relaxed);
        let modo = match si_existe {
            SiExiste::Avisar => "nuevo",
            SiExiste::Reemplazar => "reemplazar",
            SiExiste::SiSigueIgual(suma) => suma,
        };
        let cabecera = format!("{}\n{modo}\n{}\n", self.ruta, datos.len());
        let respuesta = pedir(
            &self.servidor,
            SUBIR,
            &cabecera,
            Some(&mut origen),
            avance,
            |_, _| Ok(()),
        )
        .map_err(Fallo::Otro)?;
        if respuesta.dato.is_some() {
            return Ok(());
        }
        let fallo = respuesta.fallo.unwrap_or_default();
        Err(match fallo.as_str() {
            "existe" => Fallo::Existe,
            "cambio" => Fallo::Cambio,
            "es-carpeta" => Fallo::Otro("Ya hay una carpeta con ese nombre.".to_owned()),
            "permiso" => Fallo::Otro("No tienes permiso para escribir ahí.".to_owned()),
            otro => match otro.strip_prefix("a-medias ") {
                Some(copia) => Fallo::Otro(format!(
                    "Quedó a medias: puede faltar espacio. La copia completa está en {copia}, en \
                     el servidor."
                )),
                None => Fallo::Otro("No llegó completo: puede faltar espacio.".to_owned()),
            },
        })
    }
}

/// La carpeta que contiene a `ruta`. `None` en la raíz.
pub fn superior(ruta: &str) -> Option<&str> {
    let ruta = ruta.trim_end_matches('/');
    let (antes, _) = ruta.rsplit_once('/')?;
    Some(if antes.is_empty() { "/" } else { antes })
}

pub fn unir(carpeta: &str, nombre: &str) -> String {
    format!("{}/{nombre}", carpeta.trim_end_matches('/'))
}

/// La que da `cksum`: identifica lo que se bajó para no pisar lo que otro haya cambiado.
pub fn suma(bytes: &[u8]) -> String {
    let largo = (0..)
        .map_while(|n| Some(bytes.len().checked_shr(8 * n)?).filter(|r| *r > 0))
        .map(|resto| (resto & 0xff) as u8);
    let mut suma = 0u32;
    for byte in bytes.iter().copied().chain(largo) {
        suma ^= u32::from(byte) << 24;
        for _ in 0..8 {
            let sale = suma & 0x8000_0000 != 0;
            suma = (suma << 1) ^ if sale { 0x04c1_1db7 } else { 0 };
        }
    }
    format!("{} {}", !suma, bytes.len())
}

/// El nombre lo dice el servidor: aquí no puede salir de su carpeta ni tener un significado especial,
/// como `CON` o `a:b` en Windows.
pub fn nombre_local(nombre: &str) -> String {
    let limpio: String = nombre
        .chars()
        .map(|c| match c {
            c if c.is_control() || "\\/:*?\"<>|".contains(c) => '_',
            c => c,
        })
        .take(150)
        .collect();
    let limpio = limpio.trim().trim_end_matches(['.', ' ']);
    let base = limpio.split('.').next().unwrap_or_default().trim_end();
    let base = base.to_uppercase();
    let con_numero = |p: &str| {
        base.strip_prefix(p)
            .is_some_and(|n| n.chars().count() == 1 && n != "0")
    };
    let reservado = ["", "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&base.as_str())
        && !(base.is_empty() && limpio.len() > 1)
        || con_numero("COM")
        || con_numero("LPT");
    if reservado {
        format!("_{limpio}")
    } else {
        limpio.to_owned()
    }
}

/// Un nombre que no esté usado en la carpeta: `foto.png`, `foto (2).png`…
fn ruta_libre(carpeta: &Path, nombre: &str) -> PathBuf {
    let (base, extension) = match nombre.rsplit_once('.') {
        Some((base, extension)) if !base.is_empty() => (base, format!(".{extension}")),
        _ => (nombre, String::new()),
    };
    let mut ruta = carpeta.join(nombre);
    let mut numero = 2;
    while ruta.symlink_metadata().is_ok() {
        ruta = carpeta.join(format!("{base} ({numero}){extension}"));
        numero += 1;
    }
    ruta
}

impl Archivo {
    /// Lo deja en `carpeta` sin reemplazar nada, y devuelve dónde.
    pub fn descargar(&self, carpeta: &Path, avance: &Avance) -> Result<PathBuf, String> {
        let nombre = nombre_local(self.nombre());
        let parcial = ruta_libre(carpeta, &format!("{nombre}.krust-parcial"));
        let bajado = self.bajar(&parcial, None, avance).and_then(|()| {
            let ruta = ruta_libre(carpeta, &nombre);
            std::fs::rename(&parcial, &ruta)
                .map(|()| ruta)
                .map_err(|e| format!("No se pudo guardar en este equipo: {e}"))
        });
        if bajado.is_err() {
            let _ = std::fs::remove_file(&parcial);
        }
        bajado
    }
}

/// Una carpeta temporal que solo ve el usuario, y que se borra al soltarla.
#[derive(Debug)]
pub struct CarpetaTemporal(PathBuf);

impl CarpetaTemporal {
    pub fn nueva() -> std::io::Result<Self> {
        static NUMERO: AtomicU64 = AtomicU64::new(0);
        let numero = NUMERO.fetch_add(1, Ordering::Relaxed);
        let marca = std::time::UNIX_EPOCH
            .elapsed()
            .map_or(0, |d| d.subsec_nanos());
        let base = std::env::temp_dir();
        if numero == 0 {
            borrar_olvidadas(&base);
        }
        let nombre = format!("{PREFIJO}{}-{numero}-{marca}", std::process::id());
        let ruta = base.join(nombre);
        #[cfg_attr(windows, expect(unused_mut))]
        let mut constructor = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            constructor.mode(0o700);
        }
        // Falla si ya existe: podría ser de otro usuario.
        constructor.create(&ruta)?;
        Ok(Self(ruta))
    }

    pub fn ruta(&self) -> &Path {
        &self.0
    }
}

/// Las que quedaron si Krust se cerró a la fuerza. Una reciente puede ser de otra ventana.
fn borrar_olvidadas(base: &Path) {
    const CADUCIDAD: Duration = Duration::from_secs(7 * 24 * 3600);
    for entrada in std::fs::read_dir(base).into_iter().flatten().flatten() {
        let es_suya = entrada.file_name().to_string_lossy().starts_with(PREFIJO)
            && entrada.file_type().is_ok_and(|t| t.is_dir());
        let cuando = entrada.metadata().and_then(|d| d.modified());
        if es_suya && cuando.is_ok_and(|c| c.elapsed().is_ok_and(|hace| hace > CADUCIDAD)) {
            let _ = std::fs::remove_dir_all(entrada.path());
        }
    }
}

impl Drop for CarpetaTemporal {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_suma_es_la_de_cksum() {
        // Sacadas de `cksum`.
        assert_eq!(suma(b""), "4294967295 0");
        assert_eq!(suma(b"123456789"), "930766865 9");
    }

    #[test]
    fn la_lista_se_ordena_y_no_vale_si_llega_cortada() {
        let bytes = b"fzeta\0dSub\0f.env\0fa\nb\0n4\0";
        let lista = leer_lista("/h", bytes).unwrap();
        let nombres: Vec<&str> = lista.entradas.iter().map(|e| e.nombre.as_str()).collect();
        assert_eq!(nombres, ["Sub", ".env", "a\nb", "zeta"]);
        assert!(lista.entradas[0].es_carpeta && !lista.entradas[1].es_carpeta);
        assert!(leer_lista("/h", b"fzeta\0dSub\0").is_none());
        assert!(leer_lista("/h", b"fzeta\0n4\0").is_none());
        assert!(leer_lista("/h", b"n0\0").unwrap().entradas.is_empty());
    }

    #[test]
    fn se_salta_el_saludo_y_se_lee_la_respuesta() {
        let leer = |texto: &str| {
            interpretar(&mut texto.as_bytes(), |primera, resto| {
                let mut todo = String::new();
                resto.read_to_string(&mut todo).unwrap();
                Ok(format!("{primera}|{todo}"))
            })
            .unwrap()
        };
        let r = leer("Bienvenido\nKRUST-DATOS:3\na\nb");
        assert_eq!(r.dato.as_deref(), Some("3|a\nb"));
        assert_eq!(leer("KRUST-FALLO:existe\n").fallo.unwrap(), "existe");
        let nada = leer("hola\n");
        assert!(nada.dato.is_none() && nada.fallo.is_none());
    }

    #[test]
    fn un_nombre_del_servidor_no_sale_de_su_carpeta_ni_es_especial() {
        for (nombre, esperado) in [
            ("foto año.png", "foto año.png"),
            (".env", ".env"),
            ("..", "_"),
            ("..\\..\\x.exe", ".._.._x.exe"),
            ("a:b", "a_b"),
            ("con.txt", "_con.txt"),
            ("COM1", "_COM1"),
            ("comida", "comida"),
            ("x. ", "x"),
        ] {
            assert_eq!(nombre_local(nombre), esperado, "{nombre:?}");
        }
        assert_eq!(superior("/a/b"), Some("/a"));
        assert_eq!(superior("/a"), Some("/"));
        assert_eq!(superior("/"), None);
        assert_eq!(unir("/", "a"), "/a");
    }

    #[test]
    fn los_guiones_caben_entre_comillas_simples() {
        for guion in [LISTAR, BAJAR, SUBIR] {
            assert!(!guion.contains('\''));
        }
    }

    /// Contra un servidor desechable, como la de `envio.rs`.
    #[test]
    #[ignore = "necesita un servidor SSH de prueba"]
    fn va_y_vuelve_igual_y_no_pisa_lo_ajeno() {
        let argumentos = std::env::var("KRUST_ENVIO_PRUEBA").unwrap();
        let argumentos: Vec<String> = argumentos.lines().map(str::to_owned).collect();
        let servidor = Destino::de_orden("ssh", &argumentos).unwrap();
        let local = CarpetaTemporal::nueva().unwrap();
        let (ida, vuelta) = (local.ruta().join("ida"), local.ruta().join("vuelta"));
        let casa = listar(&servidor, "").unwrap().ruta;
        let archivo = |nombre: &str| Archivo {
            servidor: servidor.clone(),
            ruta: unir(&casa, nombre),
        };
        let raro = archivo(&format!("a '$(touch x)' \"ñ\" \\n-{}", std::process::id()));
        let datos: Vec<u8> = (0..3_000_000u32).map(|n| ((n * 31) >> 3) as u8).collect();
        std::fs::write(&ida, &datos).unwrap();
        let nada = Avance::default;

        raro.subir(&ida, &SiExiste::Avisar, &nada()).unwrap();
        let lista = listar(&servidor, &casa).unwrap();
        let esta = |n: &str| {
            lista
                .entradas
                .iter()
                .any(|e| e.nombre == n && !e.es_carpeta)
        };
        assert!(esta(raro.nombre()) && !esta("x"));
        raro.bajar(&vuelta, None, &nada()).unwrap();
        assert!(std::fs::read(&vuelta).unwrap() == datos);
        assert_eq!(
            raro.subir(&ida, &SiExiste::Avisar, &nada()),
            Err(Fallo::Existe)
        );
        assert!(raro.bajar(&vuelta, Some(1024), &nada()).is_err());

        // Solo se guarda encima de lo que se bajó.
        std::fs::write(&ida, b"nuevo\n").unwrap();
        let igual = SiExiste::SiSigueIgual(suma(&datos));
        raro.subir(&ida, &igual, &nada()).unwrap();
        assert_eq!(raro.subir(&ida, &igual, &nada()), Err(Fallo::Cambio));
        std::fs::write(&ida, b"").unwrap();
        raro.subir(&ida, &SiExiste::Reemplazar, &nada()).unwrap();
        raro.bajar(&vuelta, None, &nada()).unwrap();
        assert!(std::fs::read(&vuelta).unwrap().is_empty());

        let cancelado = nada();
        cancelado.cancelado.store(true, Ordering::Relaxed);
        assert!(raro.subir(&ida, &SiExiste::Reemplazar, &cancelado).is_err());
        assert!(listar(&servidor, "/no-existe").is_err());
        assert!(archivo("no-existe").bajar(&vuelta, None, &nada()).is_err());
        let ajeno = Archivo {
            ruta: "/etc/krust".to_owned(),
            ..raro.clone()
        };
        assert!(matches!(
            ajeno.subir(&ida, &SiExiste::Avisar, &nada()),
            Err(Fallo::Otro(e)) if e.contains("permiso")
        ));
        assert!(!listar(&servidor, "/etc").unwrap().entradas.is_empty());
    }
}
