//! Copia archivos de este equipo a un servidor por SSH, para poder darle su ruta a un programa que
//! corre allí. Entra en una conexión aparte, así que solo sirve si se entra sin escribir nada.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::servidores;

/// Opciones de `ssh` que llevan un valor.
const CON_VALOR: &str = "BbcDEeFIiJLlmOoPpQRSWw";
/// Las que hacen falta para llegar al mismo servidor. Las demás son de la sesión: túneles, terminal.
const SE_REPITEN: &str = "46BbcFIiJKklmoPpS";
/// Con ellas `ssh` no abre una sesión en la que se pueda escribir.
const SIN_SESION: &str = "fGNOQsVW";

/// Van antes que las del usuario: `ssh` se queda con la primera que lee.
const PROPIAS: &[&str] = &[
    "-T",
    "-a",
    "-x",
    "-o",
    "BatchMode=yes",
    "-o",
    "ConnectTimeout=10",
    "-o",
    "ServerAliveInterval=15",
    "-o",
    "ServerAliveCountMax=4",
    "-o",
    "StrictHostKeyChecking=yes",
    "-o",
    "ClearAllForwardings=yes",
    "-o",
    "RemoteCommand=none",
    // Aprovecha una conexión compartida que ya exista, pero no deja otra abierta.
    "-o",
    "ControlMaster=no",
    // Sin el saludo del servidor, que se mezclaría con los errores.
    "-o",
    "LogLevel=ERROR",
];

const RUTA: &str = "KRUST-RUTA:";
const FALLO: &str = "KRUST-FALLO";

/// A dónde lleva una orden de `ssh`, y cómo volver a entrar.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Destino {
    programa: String,
    opciones: Vec<String>,
    /// `usuario@servidor` o un alias de `~/.ssh/config`.
    pub destino: String,
}

/// Cuánto se lleva enviado. Lo comparten la ventana y el hilo que envía.
#[derive(Default)]
pub struct Avance {
    pub enviados: AtomicU64,
    pub cancelado: AtomicBool,
}

impl Destino {
    /// `argumentos`, sin el programa. `None` si no abren una sesión en un servidor.
    pub fn de_orden(programa: &str, argumentos: &[String]) -> Option<Self> {
        let (mut opciones, mut destino) = (Vec::new(), None);
        let mut argumentos = argumentos.iter();
        while let Some(argumento) = argumentos.next() {
            if argumento == "--" {
                // Desde aquí `ssh` ya no lee opciones: lo que las parezca es parte de la orden.
                destino = destino.or_else(|| argumentos.next().cloned());
                break;
            }
            let Some(letras) = argumento.strip_prefix('-').filter(|l| !l.is_empty()) else {
                if destino.is_some() {
                    // Lo que sigue es una orden para el servidor.
                    break;
                }
                destino = Some(argumento.clone());
                continue;
            };
            // Las opciones se pueden juntar (`-tp 2200`); la que lleva valor cierra el grupo.
            for (lugar, letra) in letras.char_indices() {
                if SIN_SESION.contains(letra) {
                    return None;
                }
                let se_repite = SE_REPITEN.contains(letra);
                if !CON_VALOR.contains(letra) {
                    if se_repite {
                        opciones.push(format!("-{letra}"));
                    }
                    continue;
                }
                let pegado = &letras[lugar + letra.len_utf8()..];
                let valor = if pegado.is_empty() {
                    argumentos.next()?.clone()
                } else {
                    pegado.to_owned()
                };
                if letra == 'F' && !(valor == "none" || es_absoluta(&valor)) {
                    // Es relativa a la carpeta del shell: desde la de Krust sería otro archivo.
                    return None;
                }
                if se_repite {
                    opciones.extend([format!("-{letra}"), servidores::sin_preguntar(valor)]);
                }
                break;
            }
        }
        Some(Self {
            programa: programa.to_owned(),
            opciones,
            destino: destino.filter(|d| !d.starts_with('-'))?,
        })
    }

    /// Para correr algo en el servidor sin terminal ni preguntas.
    pub(super) fn orden(&self, remota: &str) -> Command {
        let mut orden = Command::new(&self.programa);
        crate::pty::sin_ventana(&mut orden);
        orden
            .args(PROPIAS)
            .args(&self.opciones)
            .args([self.destino.as_str(), remota]);
        orden
    }

    /// Por qué no contestó, según lo que dijo `ssh` y su código de salida.
    pub(super) fn explicar(&self, error: &str, codigo: Option<i32>) -> String {
        if error.contains("Permission denied") {
            format!(
                "{} pide contraseña. Instala una llave o cárgala en el agente desde el Gestor de \
                 SSH.",
                self.destino
            )
        } else if codigo == Some(255) {
            format!("{} {}", self.destino, servidores::explicar(error))
        } else {
            format!(
                "{} no lo admite. Solo funciona con Linux y macOS.",
                self.destino
            )
        }
    }

    /// Copia el archivo y devuelve su ruta en el servidor.
    pub fn enviar(&self, archivo: &Path, avance: &Avance) -> Result<String, String> {
        let nombre = nombre_seguro(archivo);
        let no_se_lee = |e: std::io::Error| format!("No se pudo leer {}: {e}", archivo.display());
        let mut origen = std::fs::File::open(archivo).map_err(no_se_lee)?;
        let tamano = origen.metadata().map_err(no_se_lee)?.len();
        let mut proceso = self
            .orden(&orden_de_guardar(&nombre, tamano))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("No se pudo ejecutar ssh: {e}"))?;
        let entrada = proceso.stdin.take();
        // Se escribe en otro hilo para leer a la vez lo que responda.
        let salida = std::thread::scope(|hilos| {
            hilos.spawn(|| {
                let Some(mut entrada) = entrada else { return };
                let mut trozo = vec![0; 64 * 1024];
                // Si algo falla o se cancela, al servidor le faltan datos y borra lo recibido.
                while !avance.cancelado.load(Ordering::Relaxed)
                    && let Ok(leidos @ 1..) = origen.read(&mut trozo)
                    && entrada.write_all(&trozo[..leidos]).is_ok()
                {
                    avance.enviados.fetch_add(leidos as u64, Ordering::Relaxed);
                }
            });
            proceso.wait_with_output()
        })
        .map_err(|e| format!("No se pudo ejecutar ssh: {e}"))?;
        let texto = String::from_utf8_lossy(&salida.stdout);
        if let Some(ruta) = texto.lines().find_map(|l| l.trim_end().strip_prefix(RUTA)) {
            return if se_puede_escribir(ruta) {
                Ok(ruta.to_owned())
            } else {
                Err(format!(
                    "{} guardó {nombre}, pero su ruta lleva signos y no se escribe sola.",
                    self.destino
                ))
            };
        }
        let error = String::from_utf8_lossy(&salida.stderr);
        Err(if texto.contains(FALLO) {
            format!(
                "{} no pudo guardar {nombre}: puede faltar espacio.",
                self.destino
            )
        } else {
            format!(
                "No se envió: {}",
                self.explicar(&error, salida.status.code())
            )
        })
    }
}

/// Deja solo lo que se puede escribir en una orden sin que el shell lo interprete, y la extensión.
fn nombre_seguro(archivo: &Path) -> String {
    const LARGO: usize = 80;
    let original = archivo.file_name().unwrap_or_default().to_string_lossy();
    let limpio: String = original
        .chars()
        .map(|c| match c {
            c if c.is_ascii_alphanumeric() || "._-".contains(c) => c,
            _ => '_',
        })
        .collect();
    let limpio = limpio.trim_start_matches(['.', '-']);
    match limpio {
        "" => "archivo".to_owned(),
        // Ya es todo ASCII: se puede cortar en cualquier sitio.
        largo if largo.len() > LARGO => largo[largo.len() - LARGO..]
            .trim_start_matches(['.', '-'])
            .to_owned(),
        otro => otro.to_owned(),
    }
}

/// Va dentro de `sh` porque el shell del usuario puede ser otro, como fish. Cada archivo queda en su
/// carpeta, que solo ve el usuario, y de paso se borran las de hace más de siete días.
fn orden_de_guardar(nombre: &str, tamano: u64) -> String {
    format!(
        "exec sh -c '\
         umask 077; b=\"${{XDG_CACHE_HOME:-$HOME/.cache}}/krust\"; \
         mkdir -p \"$b\" && d=$(mktemp -d \"$b/envio-XXXXXX\") || {{ echo {FALLO}; exit 1; }}; \
         trap \"rm -rf \\\"$d\\\"; exit 1\" HUP INT TERM; \
         cat > \"$d/{nombre}\" && [ \"$(wc -c < \"$d/{nombre}\")\" -eq {tamano} ] \
         || {{ rm -rf \"$d\"; echo {FALLO}; exit 1; }}; \
         trap \"\" HUP; \
         echo \"{RUTA}$d/{nombre}\"; \
         find \"$b\" -mindepth 1 -maxdepth 1 -type d -name \"envio-*\" -mtime +7 \
         -exec rm -rf {{}} + 2>/dev/null; :'"
    )
}

/// La ruta la dice el servidor: solo vale una absoluta y sin nada que un shell interprete, sea el
/// suyo o el de este equipo.
fn se_puede_escribir(ruta: &str) -> bool {
    ruta.starts_with('/')
        && ruta
            .chars()
            .all(|c| c.is_alphanumeric() || "/._-".contains(c))
}

/// También las de Git Bash, que en Windows no llevan disco.
fn es_absoluta(ruta: &str) -> bool {
    ruta.starts_with('/') || Path::new(ruta).is_absolute()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn de(orden: &str) -> Option<(String, String)> {
        let argumentos: Vec<String> = orden.split(' ').map(str::to_owned).collect();
        let d = Destino::de_orden("ssh", &argumentos)?;
        Some((d.opciones.join(" "), d.destino))
    }

    #[test]
    fn vuelve_a_entrar_igual_pero_sin_lo_propio_de_la_sesion() {
        let es = |opciones: &str, destino: &str| Some((opciones.to_owned(), destino.to_owned()));
        assert_eq!(de("ubuntu"), es("", "ubuntu"));
        assert_eq!(
            de("-tp 2200 -L 80:x:80 -i k -oUser=ana -J salto web -4 tmux -N"),
            es("-p 2200 -i k -o User=ana -J salto -4", "web")
        );
        // Tras `--` ya no hay opciones, aunque lo parezcan.
        assert_eq!(de("web -- -oProxyCommand=x"), es("", "web"));
        assert_eq!(de("-p 22 -- web -oProxyCommand=x"), es("-p 22", "web"));
        assert_eq!(de("-- -oProxyCommand=x"), None);
        assert_eq!(de("-F config web"), None);
        assert_eq!(de("-F /h/config web"), es("-F /h/config", "web"));
        // Un túnel no es una sesión.
        assert_eq!(de("-fN -L 80:x:80 web"), None);
        assert_eq!(de("-W a:22 web"), None);
        assert_eq!(de("-p"), None);
        assert_eq!(de("-v"), None);
    }

    #[test]
    fn ni_el_nombre_ni_la_ruta_pueden_ejecutar_nada() {
        let nombre = |n: &str| nombre_seguro(Path::new(n));
        assert_eq!(nombre("a'; rm $(x) año.png"), "a___rm___x__a_o.png");
        assert_eq!(nombre("-rf"), "rf");
        assert_eq!(nombre("..."), "archivo");
        let largo = nombre(&format!("{}.png", "a".repeat(300)));
        assert!(largo.len() <= 80 && largo.ends_with(".png"));

        assert!(se_puede_escribir("/h/josé/x_1.png"));
        for ruta in ["/h/$(a)'b", "/a&calc&", "/h/a b", "/h/a\rreboot", "~/a"] {
            assert!(!se_puede_escribir(ruta), "{ruta}");
        }
    }

    /// Contra un servidor desechable: `KRUST_ENVIO_PRUEBA` con los argumentos de `ssh`, uno por línea.
    #[test]
    #[ignore = "necesita un servidor SSH de prueba"]
    fn el_archivo_llega_completo_o_no_queda_nada() {
        let argumentos = std::env::var("KRUST_ENVIO_PRUEBA").unwrap();
        let argumentos: Vec<String> = argumentos.lines().map(str::to_owned).collect();
        let destino = Destino::de_orden("ssh", &argumentos).unwrap();
        let remoto = |orden: &str| {
            let salida = Command::new("ssh")
                .args(PROPIAS)
                .args(&destino.opciones)
                .args([destino.destino.as_str(), orden])
                .stdin(Stdio::null())
                .output()
                .unwrap();
            String::from_utf8_lossy(&salida.stdout).trim().to_owned()
        };
        let base = std::env::temp_dir().join(format!("krust-envio-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let archivo = base.join("foto de año.png");
        let datos: Vec<u8> = (0..3_000_000u32).map(|n| ((n * 31) >> 3) as u8).collect();
        std::fs::write(&archivo, &datos).unwrap();

        remoto(
            "mkdir -p ~/.cache/krust/envio-viejo ~/.cache/krust/ajeno; touch -d '9 days ago' ~/.cache/krust/envio-viejo ~/.cache/krust/ajeno",
        );
        let avance = Avance::default();
        let ruta = destino.enviar(&archivo, &avance).unwrap();
        assert!(ruta.ends_with("/foto_de_a_o.png"), "{ruta}");
        assert_eq!(avance.enviados.load(Ordering::Relaxed), 3_000_000);
        // `cksum` de los dos lados: el de aquí se calcula volviendo a leer lo enviado.
        let vuelta = Command::new("ssh")
            .args(PROPIAS)
            .args(&destino.opciones)
            .args([destino.destino.as_str(), &format!("cat {ruta}")])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(vuelta.stdout == datos, "llegó distinto");
        assert_eq!(remoto(&format!("stat -c %a {ruta}")), "600");
        let carpetas = remoto("ls ~/.cache/krust");
        assert!(
            carpetas.contains("ajeno") && !carpetas.contains("viejo"),
            "{carpetas}"
        );

        let cancelado = Avance::default();
        cancelado.cancelado.store(true, Ordering::Relaxed);
        assert!(destino.enviar(&archivo, &cancelado).is_err());
        assert_eq!(remoto("ls ~/.cache/krust"), carpetas);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
