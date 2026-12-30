//! Llaves SSH de este equipo y de los servidores. Krust nunca abre una llave privada: lo que hace
//! falta saber de ella lo dicen `ssh-keygen` y `ssh-add`.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use super::servidores::{self, Servidor};
use super::{Configuracion, ssh};

/// Órdenes para encender el agente de Windows. Necesitan una terminal de administrador.
pub const ENCENDER_AGENTE: &str =
    "Set-Service ssh-agent -StartupType Automatic; Start-Service ssh-agent";

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Huella {
    /// `ED25519`, `RSA`…
    pub tipo: String,
    /// `SHA256:…`.
    pub huella: String,
    pub comentario: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Llave {
    pub ruta: PathBuf,
    pub huella: Huella,
    /// `None` si no se pudo saber.
    pub con_clave: Option<bool>,
}

impl Llave {
    pub fn nombre(&self) -> String {
        servidores::nombre_de_llave(&self.ruta.to_string_lossy())
    }

    pub fn publica(&self) -> PathBuf {
        publica_de(&self.ruta)
    }
}

/// Una llave que un servidor acepta.
#[derive(Clone, PartialEq, Debug)]
pub struct Autorizada {
    /// Lo que la identifica en `authorized_keys`: solo letras, números, `+`, `/` y `=`.
    datos: String,
    pub huella: Huella,
}

pub struct Inventario {
    pub llaves: Vec<Llave>,
    /// Huellas cargadas en el agente; `None` si está apagado.
    pub agente: Option<Vec<String>>,
    /// Las que nombra `~/.ssh/config`.
    pub de_config: Vec<PathBuf>,
}

fn publica_de(ruta: &Path) -> PathBuf {
    let mut texto = ruta.as_os_str().to_owned();
    texto.push(".pub");
    PathBuf::from(texto)
}

fn orden(programa: &str) -> Command {
    let mut orden = Command::new(programa);
    crate::pty::sin_ventana(&mut orden);
    orden.stdin(Stdio::null());
    orden
}

/// Si dos rutas son la misma llave. Windows no distingue mayúsculas ni el tipo de barra.
pub fn misma_ruta(una: &Path, otra: &Path) -> bool {
    let igualar = |ruta: &Path| {
        let texto = ruta.to_string_lossy().into_owned();
        if cfg!(windows) {
            texto.replace('/', "\\").to_lowercase()
        } else {
            texto
        }
    };
    igualar(una) == igualar(otra)
}

/// Lee `256 SHA256:abc comentario con espacios (ED25519)`.
fn leer_huella(linea: &str) -> Option<Huella> {
    let (_, resto) = linea.trim().split_once(' ')?;
    let (resto, tipo) = resto.strip_suffix(')')?.rsplit_once(" (")?;
    let (huella, comentario) = resto.split_once(' ').unwrap_or((resto, ""));
    huella.contains(':').then(|| Huella {
        tipo: tipo.to_owned(),
        huella: huella.to_owned(),
        comentario: match comentario {
            "no comment" => String::new(),
            otro => otro.to_owned(),
        },
    })
}

/// Lo que hay en `~/.ssh` y en el agente. Lanza programas: va en otro hilo.
pub fn inventario() -> Inventario {
    let llaves = servidores::llaves_del_equipo()
        .into_iter()
        .map(|ruta| Llave {
            huella: huella_de(&publica_de(&ruta)).unwrap_or_default(),
            con_clave: tiene_clave(&ruta),
            ruta,
        })
        .collect();
    Inventario {
        llaves,
        agente: en_el_agente(),
        de_config: identidades(&ssh::config_del_equipo()),
    }
}

fn huella_de(publica: &Path) -> Option<Huella> {
    let salida = orden("ssh-keygen").arg("-lf").arg(publica).output().ok()?;
    leer_huella(&String::from_utf8_lossy(&salida.stdout))
}

/// Prueba a abrirla con una clave vacía. Lo que devuelve es la parte pública, y se descarta.
fn tiene_clave(ruta: &Path) -> Option<bool> {
    let salida = orden("ssh-keygen")
        .args(["-y", "-P", "", "-f"])
        .arg(ruta)
        .output()
        .ok()?;
    if salida.status.success() {
        return Some(false);
    }
    String::from_utf8_lossy(&salida.stderr)
        .contains("incorrect passphrase")
        .then_some(true)
}

fn en_el_agente() -> Option<Vec<String>> {
    let salida = orden("ssh-add").arg("-l").output().ok()?;
    match salida.status.code() {
        Some(0) => Some(
            String::from_utf8_lossy(&salida.stdout)
                .lines()
                .filter_map(leer_huella)
                .map(|h| h.huella)
                .collect(),
        ),
        // En marcha y sin llaves.
        Some(1) => Some(Vec::new()),
        _ => None,
    }
}

/// Rutas de las líneas `IdentityFile`.
fn identidades(config: &str) -> Vec<PathBuf> {
    config
        .lines()
        .filter_map(|linea| {
            let (nombre, valor) = linea
                .trim()
                .split_once(|c: char| c.is_whitespace() || c == '=')?;
            nombre.eq_ignore_ascii_case("identityfile").then_some(())?;
            let valor = valor.trim_matches(['=', ' ', '\t', '"']);
            let casa = std::env::home_dir()?;
            let relativa = ["~/", "~\\", "%d/"]
                .iter()
                .find_map(|inicio| valor.strip_prefix(inicio));
            Some(match relativa {
                Some(resto) => casa.join(resto.replace('/', std::path::MAIN_SEPARATOR_STR)),
                None => PathBuf::from(valor),
            })
        })
        .collect()
}

fn fallo(que: &str, salida: &std::process::Output) -> String {
    let error = String::from_utf8_lossy(&salida.stderr);
    format!("{que} {}", error.trim())
}

/// Carga en el agente una llave sin clave. Con clave hace falta una terminal donde escribirla.
pub fn cargar(ruta: &Path) -> Result<(), String> {
    en_agente(&[], ruta, "No se pudo cargar en el agente.")
}

pub fn descargar(ruta: &Path) -> Result<(), String> {
    en_agente(&["-d"], ruta, "No se pudo quitar del agente.")
}

fn en_agente(opciones: &[&str], ruta: &Path, que: &str) -> Result<(), String> {
    let salida = orden("ssh-add")
        .args(opciones)
        .arg(ruta)
        .output()
        .map_err(|e| format!("No se pudo ejecutar ssh-add: {e}"))?;
    if salida.status.success() {
        Ok(())
    } else {
        Err(fallo(que, &salida))
    }
}

/// Por qué no sirve como nombre de archivo de una llave.
pub fn error_de_nombre(nombre: &str) -> Option<&'static str> {
    if nombre.is_empty() {
        return Some("Escribe un nombre.");
    }
    let valido = nombre
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c));
    if !valido || nombre.starts_with(['.', '-']) || nombre.ends_with('.') {
        return Some("Usa letras sin tilde, números, guiones y puntos.");
    }
    if nombre.ends_with(".pub") {
        return Some("«.pub» lo lleva solo la parte pública.");
    }
    let propios = [
        "config",
        "known_hosts",
        "authorized_keys",
        "environment",
        "rc",
    ];
    propios
        .contains(&nombre.to_lowercase().as_str())
        .then_some("Ese nombre lo usa SSH para otra cosa.")
}

/// Crea una llave ED25519 sin clave en `~/.ssh`.
pub fn crear(nombre: &str) -> Result<PathBuf, String> {
    if let Some(error) = error_de_nombre(nombre) {
        return Err(error.to_owned());
    }
    let ruta = servidores::carpeta_ssh()
        .ok_or("No se encontró la carpeta personal.")?
        .join(nombre);
    if ruta.exists() || publica_de(&ruta).exists() {
        return Err(format!("Ya existe {}.", ruta.display()));
    }
    servidores::generar_llave(&ruta, nombre)?;
    Ok(ruta)
}

/// Copia sin reemplazar lo que ya hay.
fn copiar_nuevo(desde: &Path, hacia: &Path) -> Result<(), String> {
    let error = |e: std::io::Error| format!("No se pudo copiar a {}: {e}", hacia.display());
    let mut origen = std::fs::File::open(desde).map_err(error)?;
    let mut opciones = std::fs::OpenOptions::new();
    opciones.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opciones.mode(0o600);
    }
    let mut destino = opciones.open(hacia).map_err(error)?;
    std::io::copy(&mut origen, &mut destino)
        .and_then(|_| destino.sync_all())
        .map_err(|e| {
            let _ = std::fs::remove_file(hacia);
            error(e)
        })
}

/// Copia las dos partes de una llave y deja la privada solo para el usuario, si se puede.
fn copiar_par(desde: &Path, hacia: &Path) -> Result<(), String> {
    if hacia.exists() || publica_de(hacia).exists() {
        return Err(format!("Ya existe {}.", hacia.display()));
    }
    copiar_nuevo(desde, hacia)?;
    copiar_nuevo(&publica_de(desde), &publica_de(hacia)).inspect_err(|_| {
        let _ = std::fs::remove_file(hacia);
    })
}

/// Copia la llave a otra carpeta. Solo si tiene clave: sin ella, quien vea la copia puede entrar.
pub fn exportar(llave: &Path, carpeta: &Path) -> Result<PathBuf, String> {
    if tiene_clave(llave) != Some(true) {
        return Err("Primero ponle una contraseña: así la copia va cifrada.".to_owned());
    }
    if !carpeta.is_absolute() || !carpeta.is_dir() {
        return Err("Esa carpeta no existe.".to_owned());
    }
    let nombre = llave.file_name().ok_or("La llave no tiene nombre.")?;
    let destino = carpeta.join(nombre);
    copiar_par(llave, &destino)?;
    Ok(destino)
}

/// Trae a `~/.ssh` una llave exportada, con su `.pub` al lado.
pub fn importar(origen: &Path) -> Result<PathBuf, String> {
    let origen = match origen.extension() {
        Some(e) if e == "pub" => origen.with_extension(""),
        _ => origen.to_owned(),
    };
    if !origen.is_file() {
        return Err("Ese archivo no existe.".to_owned());
    }
    if huella_de(&publica_de(&origen)).is_none() {
        return Err("Falta a su lado la parte pública, con el mismo nombre y .pub.".to_owned());
    }
    let nombre = origen
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let Some(error) = error_de_nombre(&nombre) {
        return Err(error.to_owned());
    }
    let carpeta = servidores::carpeta_ssh().ok_or("No se encontró la carpeta personal.")?;
    servidores::crear_carpeta(&carpeta)
        .map_err(|e| format!("No se pudo crear {}: {e}", carpeta.display()))?;
    let destino = carpeta.join(nombre);
    copiar_par(&origen, &destino)?;
    servidores::dejar_solo_al_usuario(&destino)?;
    Ok(destino)
}

/// Manda a la papelera las dos partes de la llave.
pub fn a_la_papelera(ruta: &Path) -> Result<(), String> {
    crate::papelera::enviar(&[ruta, &publica_de(ruta)])
}

/// Busca una llave pública en una línea de `authorized_keys`, que puede empezar con opciones.
fn llave_de_linea(linea: &str) -> Option<(&str, &str, String)> {
    let linea = linea.trim();
    if linea.starts_with('#') {
        return None;
    }
    let partes: Vec<&str> = linea.split_whitespace().collect();
    let lugar = partes.windows(2).position(|par| {
        let tipo = ["ssh-", "ecdsa-", "sk-"]
            .iter()
            .any(|inicio| par[0].starts_with(inicio));
        tipo && par[1].starts_with("AAAA") && servidores::llave_publica(&par.join(" ")).is_some()
    })?;
    Some((
        partes[lugar],
        partes[lugar + 1],
        partes[lugar + 2..].join(" "),
    ))
}

/// Huella de una llave pública que no está en un archivo.
fn huella_de_texto(tipo: &str, datos: &str) -> Option<Huella> {
    let mut proceso = orden("ssh-keygen")
        .args(["-lf", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let escrito = proceso
        .stdin
        .take()
        .map(|mut entrada| writeln!(entrada, "{tipo} {datos}"));
    let salida = proceso.wait_with_output().ok()?;
    escrito?.ok()?;
    leer_huella(&String::from_utf8_lossy(&salida.stdout))
}

/// Lo que sale antes, como un saludo del servidor, no cuenta.
const INICIO: &str = "KRUST-INICIO";

/// Opciones para no quedarse esperando ni entrar con otra cosa que una llave, en una conexión nueva.
const SOLO_CON_LLAVE: &[&str] = &[
    "-o",
    "BatchMode=yes",
    "-o",
    "ConnectTimeout=6",
    "-o",
    "ServerAliveInterval=5",
    "-o",
    "ServerAliveCountMax=3",
    "-o",
    "StrictHostKeyChecking=yes",
    "-o",
    "PreferredAuthentications=publickey",
    "-o",
    "ControlMaster=no",
    "-o",
    "ControlPath=none",
];

fn ssh_a(servidor: &Servidor, mas: &[&str], remota: &str) -> Command {
    let mut orden = orden("ssh");
    // La prueba no debe tocar los servidores conocidos del usuario.
    #[cfg(test)]
    if let Ok(archivo) = std::env::var("KRUST_SSH_CONOCIDOS") {
        orden.args(["-o", &format!("UserKnownHostsFile={archivo}")]);
    }
    orden
        .args(SOLO_CON_LLAVE)
        .args(mas)
        .args(servidor.opciones_sin_preguntar())
        .args([servidor.destino.as_str(), remota]);
    orden
}

/// Llaves autorizadas en el servidor. No cambia nada en él.
pub fn autorizadas(servidor: &Servidor) -> Result<Vec<Autorizada>, String> {
    let remota =
        format!("exec sh -c 'echo {INICIO}; cat \"$HOME/.ssh/authorized_keys\" 2>/dev/null; :'");
    let salida = ssh_a(servidor, &["-T"], &remota)
        .output()
        .map_err(|e| format!("No se pudo ejecutar ssh: {e}"))?;
    let texto = String::from_utf8_lossy(&salida.stdout);
    let Some((_, lista)) = texto.split_once(INICIO) else {
        let error = String::from_utf8_lossy(&salida.stderr);
        return Err(format!(
            "{}: {}",
            servidor.nombre,
            servidores::explicar(&error)
        ));
    };
    let mut llaves: Vec<Autorizada> = Vec::new();
    for (tipo, datos, comentario) in lista.lines().filter_map(llave_de_linea) {
        if llaves.iter().any(|l| l.datos == datos) {
            continue;
        }
        if let Some(huella) = huella_de_texto(tipo, datos) {
            llaves.push(Autorizada {
                datos: datos.to_owned(),
                huella: Huella {
                    comentario,
                    ..huella
                },
            });
        }
    }
    Ok(llaves)
}

/// La última llave que aceptó el servidor. Con un servidor intermedio salen también las de él, antes.
fn aceptada_en(registro: &str) -> Option<&str> {
    let linea = registro
        .lines()
        .rfind(|l| l.contains("Server accepts key:"))?;
    linea.split_whitespace().find(|p| p.starts_with("SHA256:"))
}

/// Entra en una conexión nueva y devuelve la huella de la llave con la que lo hizo.
fn entrar(servidor: &Servidor) -> Result<String, String> {
    let salida = ssh_a(servidor, &["-v", "-T"], "exit")
        .output()
        .map_err(|e| format!("No se pudo ejecutar ssh: {e}"))?;
    let registro = String::from_utf8_lossy(&salida.stderr);
    if !salida.status.success() {
        return Err(servidores::explicar(&registro).to_owned());
    }
    aceptada_en(&registro)
        .map(str::to_owned)
        .ok_or_else(|| "no se pudo saber con qué llave se entró.".to_owned())
}

/// Va dentro de `sh`. Guarda una copia, quita la llave y espera a que Krust confirme que aún se
/// entra. Si la confirmación no llega, también porque se cortó la conexión, deja todo como estaba.
fn orden_de_quitar(datos: &str) -> String {
    format!(
        "exec sh -c '\
         trap \"\" PIPE; umask 077; \
         f=\"$HOME/.ssh/authorized_keys\"; c=\"$f.krust-$(date +%Y%m%d-%H%M%S)\"; \
         grep -qF \"{datos}\" \"$f\" || {{ echo KRUST-FALTA; exit 1; }}; \
         cp -p \"$f\" \"$c\" && cmp -s \"$f\" \"$c\" || {{ echo KRUST-SIN-COPIA; exit 1; }}; \
         volver() {{ cat \"$c\" > \"$f\" && cmp -s \"$f\" \"$c\" \
         && echo KRUST-IGUAL || echo \"KRUST-ROTO $c\"; exit 1; }}; \
         trap volver HUP TERM INT; \
         grep -vF \"{datos}\" \"$c\" > \"$f\" || volver; \
         grep -qF \"{datos}\" \"$f\" && volver; \
         echo KRUST-LISTO; read r; [ \"$r\" = queda ] || volver; \
         echo \"KRUST-HECHO $c\"'"
    )
}

/// Quita una llave del servidor, solo si se comprueba antes y después que se entra con otra.
/// Devuelve dónde quedó la copia.
pub fn quitar_del_servidor(servidor: &Servidor, llave: &Autorizada) -> Result<String, String> {
    let comprobar = || -> Result<(), String> {
        if entrar(servidor)? == llave.huella.huella {
            return Err(
                "se entra justo con esa llave. Elige otra en «Editar» y vuelve a probar."
                    .to_owned(),
            );
        }
        Ok(())
    };
    comprobar().map_err(|e| format!("No se quitó. {}: {e}", servidor.nombre))?;
    let mut proceso = ssh_a(servidor, &["-T"], &orden_de_quitar(&llave.datos))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("No se pudo ejecutar ssh: {e}"))?;
    let mut entrada = proceso.stdin.take();
    let mut lineas = proceso
        .stdout
        .take()
        .into_iter()
        .flat_map(|s| BufReader::new(s).lines().map_while(Result::ok));
    let mut siguiente = || lineas.find(|l| l.starts_with("KRUST-"));
    let mut motivo = String::new();
    let mut respuesta = siguiente();
    if respuesta.as_deref() == Some("KRUST-LISTO") {
        let veredicto = match comprobar() {
            Ok(()) => "queda",
            Err(error) => {
                motivo = format!(" Sin ella, {error}");
                "vuelve"
            }
        };
        if let Some(entrada) = &mut entrada {
            let _ = writeln!(entrada, "{veredicto}").and_then(|()| entrada.flush());
        }
        respuesta = siguiente();
    }
    drop(entrada);
    let _ = proceso.wait();
    let respuesta = respuesta.unwrap_or_default();
    match respuesta.split_once(' ').unwrap_or((&respuesta, "")) {
        ("KRUST-HECHO", copia) => Ok(copia.to_owned()),
        ("KRUST-FALTA", _) => Err("Esa llave ya no estaba en el servidor.".to_owned()),
        ("KRUST-SIN-COPIA", _) => {
            Err("No se quitó: el servidor no pudo guardar antes una copia.".to_owned())
        }
        ("KRUST-IGUAL", _) => Err(format!(
            "No se quitó: el servidor quedó como estaba.{motivo}"
        )),
        ("KRUST-ROTO", copia) => Err(format!(
            "El servidor no pudo deshacer el cambio. No cierres tus sesiones: la copia está en {copia}"
        )),
        _ => Err(
            "Se cortó la conexión. El servidor deshace el cambio si no llegó a confirmarse; \
             revisa sus llaves."
                .to_owned(),
        ),
    }
}

/// Lo último que se supo de entrar a un servidor con su llave.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Prueba {
    pub entra: bool,
    /// Segundos desde 1970.
    pub fecha: u64,
}

/// Resultados de «Probar acceso», por destino y llave. Van aparte de `config.toml`.
#[derive(Serialize, Deserialize, Default)]
pub struct Pruebas {
    #[serde(default)]
    pruebas: BTreeMap<String, Prueba>,
}

impl Pruebas {
    fn ruta() -> Option<PathBuf> {
        Some(Configuracion::ruta()?.parent()?.join("ssh.toml"))
    }

    fn clave(servidor: &Servidor) -> String {
        format!(
            "{}:{} {}",
            servidor.destino, servidor.puerto, servidor.llave
        )
    }

    /// Son solo un recuerdo: si el archivo falta o está dañado, se empieza de nuevo.
    pub fn leer() -> Self {
        Self::ruta()
            .and_then(|r| std::fs::read_to_string(r).ok())
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn de(&self, servidor: &Servidor) -> Option<Prueba> {
        self.pruebas.get(&Self::clave(servidor)).copied()
    }

    /// Anota el resultado y olvida los de servidores que ya no están.
    pub fn anotar(servidor: &Servidor, entra: bool, guardados: &[Servidor]) {
        let fecha = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut todas = Self::leer();
        todas
            .pruebas
            .retain(|clave, _| guardados.iter().any(|s| Self::clave(s) == *clave));
        todas
            .pruebas
            .insert(Self::clave(servidor), Prueba { entra, fecha });
        if let (Some(ruta), Ok(texto)) = (Self::ruta(), toml::to_string(&todas)) {
            let temporal = ruta.with_extension("toml.tmp");
            let _ =
                std::fs::write(&temporal, texto).and_then(|()| std::fs::rename(&temporal, ruta));
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lee_la_huella_aunque_el_comentario_lleve_espacios() {
        let h = leer_huella("256 SHA256:ab+/c mi laptop (casa) (ED25519)\n").unwrap();
        assert_eq!(h.tipo, "ED25519");
        assert_eq!(h.huella, "SHA256:ab+/c");
        assert_eq!(h.comentario, "mi laptop (casa)");
        assert_eq!(
            leer_huella("256 SHA256:a no comment (RSA)")
                .unwrap()
                .comentario,
            ""
        );
        assert!(leer_huella("The agent has no identities.").is_none());
    }

    #[test]
    fn de_authorized_keys_salen_solo_llaves_bien_formadas() {
        let datos = format!("AAAA{}", "b".repeat(60));
        let con_opciones =
            format!("command=\"echo ssh-rsa hola\",no-pty ssh-ed25519 {datos} ana en casa");
        let (tipo, leidos, comentario) = llave_de_linea(&con_opciones).unwrap();
        assert_eq!((tipo, leidos), ("ssh-ed25519", datos.as_str()));
        assert_eq!(comentario, "ana en casa");
        assert!(llave_de_linea(&format!("# ssh-ed25519 {datos}")).is_none());
        assert!(llave_de_linea(&format!("ssh-ed25519 {datos}\";reboot;\"")).is_none());
        assert!(llave_de_linea("Bienvenido al servidor").is_none());
    }

    #[test]
    fn vale_la_ultima_llave_aceptada() {
        let registro = "debug1: Server accepts key: C:\\k ED25519 SHA256:salto explicit\r\n\
                        debug1: Offering public key: x ED25519 SHA256:otra\r\n\
                        debug1: Server accepts key: mi llave ED25519 SHA256:final explicit agent\r\n";
        assert_eq!(aceptada_en(registro), Some("SHA256:final"));
        assert_eq!(aceptada_en("debug1: Authenticated"), None);
    }

    #[test]
    fn los_nombres_de_llave_no_salen_de_la_carpeta_ni_pisan_archivos_de_ssh() {
        for malo in [
            "",
            "../x",
            "a/b",
            "a\\b",
            "-f",
            ".x",
            "a.pub",
            "config",
            "Known_Hosts",
        ] {
            assert!(error_de_nombre(malo).is_some(), "{malo}");
        }
        assert_eq!(error_de_nombre("mi_servidor-2"), None);
    }

    #[test]
    fn las_identidades_de_config_se_resuelven_desde_la_carpeta_personal() {
        let leidas = identidades("Host a\n  IdentityFile ~/.ssh/k\n  identityfile=\"/x/y\"\n");
        let casa = std::env::home_dir().unwrap();
        assert!(misma_ruta(&leidas[0], &casa.join(".ssh").join("k")));
        assert_eq!(leidas[1], PathBuf::from("/x/y"));
    }

    /// Crea, exporta y carga llaves de verdad en una carpeta temporal.
    #[test]
    fn exportar_exige_clave_y_no_reemplaza() {
        let base = std::env::temp_dir().join(format!("krust_llaves_{}", std::process::id()));
        let destino = base.join("copia");
        std::fs::create_dir_all(&destino).unwrap();
        let llave = base.join("k");
        servidores::generar_llave(&llave, "prueba").unwrap();
        assert_eq!(tiene_clave(&llave), Some(false));
        assert!(exportar(&llave, &destino).is_err());
        assert!(!destino.join("k").exists());

        let cambio = orden("ssh-keygen")
            .args(["-q", "-p", "-P", "", "-N", "clave-de-prueba", "-f"])
            .arg(&llave)
            .output()
            .unwrap();
        assert!(cambio.status.success());
        assert_eq!(tiene_clave(&llave), Some(true));
        let copia = exportar(&llave, &destino).unwrap();
        assert_eq!(tiene_clave(&copia), Some(true));
        assert_eq!(
            huella_de(&publica_de(&copia)),
            huella_de(&publica_de(&llave))
        );
        assert!(exportar(&llave, &destino).is_err());
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Contra un servidor desechable: `KRUST_SSH_PRUEBA="destino|puerto|llave_a|llave_b"`, con las
    /// dos llaves ya autorizadas.
    #[test]
    #[ignore = "necesita un servidor SSH de prueba"]
    fn quita_una_llave_solo_si_se_entra_con_otra() {
        let datos = std::env::var("KRUST_SSH_PRUEBA").unwrap();
        let partes: Vec<&str> = datos.split('|').collect();
        let con = |llave: &str| Servidor {
            nombre: "prueba".to_owned(),
            destino: partes[0].to_owned(),
            puerto: partes[1].parse().unwrap(),
            llave: llave.to_owned(),
            ..Servidor::default()
        };
        let (a, b) = (con(partes[2]), con(partes[3]));
        let huella_b = huella_de(&publica_de(Path::new(partes[3]))).unwrap();
        let lista = autorizadas(&a).unwrap();
        assert_eq!(lista.len(), 2, "{lista:?}");
        let de_b = lista
            .iter()
            .find(|l| l.huella.huella == huella_b.huella)
            .unwrap();
        // Con la misma llave no se toca nada.
        assert!(quitar_del_servidor(&b, de_b).is_err());
        assert_eq!(autorizadas(&a).unwrap(), lista);

        // Si la conexión se corta antes de confirmar, se restaura.
        let mut cortada = ssh_a(&a, &["-T"], &orden_de_quitar(&de_b.datos))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut linea = String::new();
        BufReader::new(cortada.stdout.take().unwrap())
            .read_line(&mut linea)
            .unwrap();
        assert_eq!(linea.trim(), "KRUST-LISTO");
        assert_eq!(autorizadas(&a).unwrap().len(), 1);
        cortada.kill().unwrap();
        cortada.wait().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert_eq!(autorizadas(&a).unwrap(), lista);

        let copia = quitar_del_servidor(&a, de_b).unwrap();
        assert!(copia.contains("authorized_keys.krust-"), "{copia}");
        assert_eq!(autorizadas(&a).unwrap().len(), 1);
        assert!(entrar(&b).is_err());
        assert!(entrar(&a).is_ok());
    }
}
