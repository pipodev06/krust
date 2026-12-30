//! Servidores SSH guardados en Krust y las llaves con las que se entra. Las contraseñas nunca pasan
//! por aquí: las pide `ssh` en su terminal.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use super::{Perfil, es_cero};

pub const PUERTO_SSH: u16 = 22;

/// Si se entra sin escribir nada (`None` si no se llegó a saber) y cómo decirlo.
pub type Respuesta = (Option<bool>, String);

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Servidor {
    pub nombre: String,
    /// `usuario@servidor`.
    pub destino: String,
    /// 0 es el que diga `~/.ssh/config` o, si no dice nada, el 22.
    #[serde(skip_serializing_if = "es_cero")]
    pub puerto: u16,
    /// Archivo de la llave privada; vacío entra con contraseña.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub llave: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub color: String,
    /// Con cuáles se junta en el panel lateral.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub grupo: String,
    /// `usuario@servidor:puerto` por el que se pasa antes de llegar.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub salto: String,
    /// Se ejecuta al entrar; después queda la terminal.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub comando: String,
    /// Avisa al servidor cada 30 segundos, para que no corte por inactividad.
    #[serde(skip_serializing_if = "es_falso")]
    pub mantener_viva: bool,
    #[serde(skip_serializing_if = "es_falso")]
    pub comprimir: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tuneles: Vec<Tunel>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum TipoDeTunel {
    /// Un puerto de este equipo lleva a algo que alcanza el servidor.
    #[default]
    Local,
    /// Un puerto del servidor lleva a algo que alcanza este equipo.
    Remoto,
    /// Un proxy en este equipo que sale por el servidor.
    Socks,
}

/// Un puerto que se abre mientras dura la sesión.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Tunel {
    pub tipo: TipoDeTunel,
    pub puerto: u16,
    /// `servidor:puerto`. No cuenta en uno SOCKS.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub destino: String,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "así lo pide serde")]
fn es_falso(valor: &bool) -> bool {
    !valor
}

impl Tunel {
    fn opcion(&self) -> [String; 2] {
        let Self {
            puerto, destino, ..
        } = self;
        let (letra, valor) = match self.tipo {
            TipoDeTunel::Local => ("-L", format!("{puerto}:{destino}")),
            TipoDeTunel::Remoto => ("-R", format!("{puerto}:{destino}")),
            TipoDeTunel::Socks => ("-D", puerto.to_string()),
        };
        [letra.to_owned(), valor]
    }

    /// Lo que va tras `-L`, `-R` o `-D`. Con una dirección delante del puerto no se puede guardar.
    fn de_opcion(letra: char, valor: &str) -> Option<Self> {
        let (tipo, puerto, destino) = match letra {
            'D' => (TipoDeTunel::Socks, valor, ""),
            'R' => {
                let (puerto, destino) = valor.split_once(':')?;
                (TipoDeTunel::Remoto, puerto, destino)
            }
            _ => {
                let (puerto, destino) = valor.split_once(':')?;
                (TipoDeTunel::Local, puerto, destino)
            }
        };
        let tunel = Self {
            tipo,
            puerto: puerto.parse().ok()?,
            destino: destino.to_owned(),
        };
        tunel.es_valido().then_some(tunel)
    }

    pub fn es_valido(&self) -> bool {
        let destino_valido = || {
            let Some((maquina, puerto)) = self.destino.rsplit_once(':') else {
                return false;
            };
            // Una dirección IPv6 va entre corchetes.
            let ipv6 = maquina.starts_with('[') && maquina.ends_with(']');
            !maquina.is_empty()
                && (ipv6 || !maquina.contains(':'))
                && !maquina.contains(|c: char| c.is_whitespace() || c.is_control())
                && puerto.parse::<u16>().is_ok_and(|p| p != 0)
        };
        self.puerto != 0 && (self.tipo == TipoDeTunel::Socks || destino_valido())
    }
}

const MANTENER_VIVA: &str = "ServerAliveInterval=30";

/// Al terminar el comando de entrada queda la terminal, como si se hubiera escrito en ella.
const SIGUE_ABIERTA: &str = "; exec \"$SHELL\" -l";

/// Para entrar por otro servidor sin que se quede esperando una respuesta que nadie verá.
pub(super) fn sin_preguntar(opcion: String) -> String {
    if opcion.starts_with("ProxyCommand=") {
        opcion.replacen(" -W ", " -o BatchMode=yes -o ConnectTimeout=6 -W ", 1)
    } else {
        opcion
    }
}

/// El programa `ssh`, entre comillas y con su ruta: en Windows, sin ella no siempre lo encuentra.
fn programa_ssh() -> &'static str {
    static PROGRAMA: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PROGRAMA.get_or_init(|| {
        let ruta = if cfg!(windows) {
            crate::pty::buscar_en_path("ssh.exe")
        } else {
            None
        };
        ruta.and_then(|r| entre_comillas(&r.to_string_lossy()))
            .unwrap_or_else(|| "ssh".to_owned())
    })
}

/// Una ruta para `ProxyCommand`, que la lee primero `ssh` y luego un shell. `None` si lleva signos
/// que el shell interpretaría.
fn entre_comillas(ruta: &str) -> Option<String> {
    let raro = |c: char| "\"$`".contains(c) || c.is_control();
    (!ruta.contains(raro)).then(|| format!("\"{}\"", ruta.replace('%', "%%")))
}

/// Nombre del archivo de una llave: `ssh_ubuntu`.
pub fn nombre_de_llave(ruta: &str) -> String {
    Path::new(ruta)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl Servidor {
    /// El servidor al que entra un perfil con el programa `ssh`, y los argumentos que no se pueden
    /// guardar en un servidor.
    pub fn desde_perfil(perfil: &Perfil) -> (Self, Vec<String>) {
        /// Opciones de `ssh` que llevan un valor.
        const CON_VALOR: &str = "BbcDEeFIiJLlmOoPpQRSWw";
        let mut servidor = Self {
            nombre: perfil.nombre.clone(),
            color: perfil.color.clone(),
            ..Self::default()
        };
        let (mut usuario, mut sobran) = (String::new(), Vec::new());
        let mut argumentos = perfil.argumentos.iter();
        while let Some(argumento) = argumentos.next() {
            let Some(opcion) = argumento.strip_prefix('-').and_then(|a| a.chars().next()) else {
                if servidor.destino.is_empty() {
                    servidor.poner_destino(argumento);
                } else {
                    // Una orden para el servidor: lo que sigue ya no es de `ssh`.
                    let mut orden = vec![argumento.as_str()];
                    orden.extend(argumentos.map(String::as_str));
                    let orden = orden.join(" ");
                    let orden = orden.strip_suffix(SIGUE_ABIERTA).unwrap_or(&orden);
                    servidor.comando = orden.to_owned();
                    break;
                }
                continue;
            };
            // El valor va pegado (`-p22`) o en el argumento siguiente.
            let pegado = argumento.get(2..).unwrap_or_default();
            let valor = if !CON_VALOR.contains(opcion) {
                None
            } else if pegado.is_empty() {
                argumentos.next().cloned()
            } else {
                Some(pegado.to_owned())
            };
            let entendido = match (opcion, valor.as_deref()) {
                ('p', Some(v)) => v.parse().map(|p| servidor.puerto = p).is_ok(),
                ('i', Some(v)) if servidor.llave.is_empty() => {
                    servidor.llave = v.to_owned();
                    true
                }
                ('l', Some(v)) => {
                    usuario = v.to_owned();
                    true
                }
                ('J', Some(v)) if servidor.salto.is_empty() => {
                    servidor.salto = v.to_owned();
                    let entendido = servidor.error_de_salto().is_none();
                    if !entendido {
                        servidor.salto.clear();
                    }
                    entendido
                }
                ('L' | 'R' | 'D', Some(v)) => Tunel::de_opcion(opcion, v)
                    .map(|t| servidor.tuneles.push(t))
                    .is_some(),
                ('C', None) if pegado.is_empty() => {
                    servidor.comprimir = true;
                    true
                }
                // Con un comando la pone Krust, y sin él no hace falta.
                ('t', None) if pegado.is_empty() => true,
                ('o', Some(MANTENER_VIVA)) => {
                    servidor.mantener_viva = true;
                    true
                }
                // Las pone Krust.
                ('o', Some("IdentitiesOnly=yes" | "AddKeysToAgent=yes")) => true,
                _ => false,
            };
            if !entendido {
                sobran.push(argumento.clone());
                if pegado.is_empty() {
                    sobran.extend(valor);
                }
            }
        }
        if !usuario.is_empty() && !servidor.destino.is_empty() && !servidor.destino.contains('@') {
            servidor.destino = format!("{usuario}@{}", servidor.destino);
        }
        (servidor, sobran)
    }

    /// Qué le falta o está mal en el destino. Uno que empiece con `-` sería una opción de `ssh`.
    pub fn error_de_destino(&self) -> Option<&'static str> {
        let destino = self.destino.as_str();
        let maquina = destino.rsplit('@').next().unwrap_or_default();
        if destino.is_empty() || maquina.is_empty() {
            Some("Falta el servidor.")
        } else if destino.starts_with(['-', '@'])
            || maquina.starts_with('-')
            || destino.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            Some("Escribe usuario@servidor.")
        } else {
            None
        }
    }

    fn error_de_salto(&self) -> Option<&'static str> {
        if self.salto.is_empty() {
            return None;
        }
        let salto = self.servidor_de_salto();
        // Va en una orden que lee un shell.
        let seguro = |c: char| c.is_ascii_alphanumeric() || "._-@:".contains(c);
        (salto.error_de_destino().is_some() || !salto.destino.chars().all(seguro))
            .then_some("El servidor de salto va como usuario@servidor.")
    }

    /// Qué está mal en lo que no es el destino.
    pub fn error_de_opciones(&self) -> Option<&'static str> {
        if let Some(error) = self.error_de_salto() {
            Some(error)
        } else if self.comando.chars().any(char::is_control) {
            Some("El comando va en una sola línea.")
        } else if self.tuneles.iter().any(|t| !t.es_valido()) {
            Some("A un túnel le falta el puerto o el destino, como localhost:5432.")
        } else {
            None
        }
    }

    /// El servidor de salto, con su puerto. Sin salto, uno vacío.
    pub fn servidor_de_salto(&self) -> Self {
        let mut salto = Self::default();
        salto.poner_destino(&self.salto);
        salto
    }

    /// Cómo llegar por el servidor de salto. No es `-J` porque ese no le ofrece la llave elegida.
    fn orden_de_salto(&self) -> Option<String> {
        if self.salto.is_empty() || self.error_de_salto().is_some() {
            return None;
        }
        let salto = self.servidor_de_salto();
        let mut orden = format!("ProxyCommand={}", programa_ssh());
        if !self.llave.is_empty()
            && let Some(llave) = entre_comillas(&self.llave)
        {
            orden += &format!(" -i {llave}");
        }
        if salto.puerto != 0 {
            orden += &format!(" -p {}", salto.puerto);
        }
        Some(format!("{orden} -W \"[%h]:%p\" {}", salto.destino))
    }

    /// Entiende también lo que se suele pegar: `ssh ana@10.0.0.5 -p 2222` y `ana@10.0.0.5:2222`.
    pub fn poner_destino(&mut self, texto: &str) {
        let texto = texto.trim();
        let mut partes = texto
            .strip_prefix("ssh ")
            .unwrap_or(texto)
            .split_whitespace();
        let mut destino = "";
        while let Some(parte) = partes.next() {
            if parte == "-p" {
                if let Some(puerto) = partes.next().and_then(|p| p.parse().ok()) {
                    self.puerto = puerto;
                }
            } else if destino.is_empty() {
                destino = parte;
            } else {
                // No se entiende: se deja como está para que se vea el error.
                self.destino = texto.to_owned();
                return;
            }
        }
        // Una dirección IPv6 lleva varios dos puntos.
        if let Some((maquina, puerto)) = destino.split_once(':')
            && let Ok(puerto) = puerto.parse()
        {
            self.puerto = puerto;
            destino = maquina;
        }
        self.destino = destino.to_owned();
    }

    /// Las que hacen falta para llegar, sin las de la sesión.
    fn opciones(&self) -> Vec<String> {
        let mut opciones = Vec::new();
        if self.puerto != 0 {
            opciones.extend(["-p".to_owned(), self.puerto.to_string()]);
        }
        if !self.llave.is_empty() {
            opciones.extend(["-i".to_owned(), self.llave.clone()]);
            // Sin esto se ofrecen antes las demás llaves, y el servidor puede cortar por intentos.
            opciones.extend(["-o".to_owned(), "IdentitiesOnly=yes".to_owned()]);
            // Con el agente de SSH en marcha, la clave de la llave se escribe una vez.
            opciones.extend(["-o".to_owned(), "AddKeysToAgent=yes".to_owned()]);
        }
        if let Some(salto) = self.orden_de_salto() {
            opciones.extend(["-o".to_owned(), salto]);
        }
        opciones
    }

    /// Para una conexión en segundo plano: tampoco pregunta el servidor de salto.
    pub(super) fn opciones_sin_preguntar(&self) -> Vec<String> {
        self.opciones().into_iter().map(sin_preguntar).collect()
    }

    pub fn perfil(&self) -> Perfil {
        let mut argumentos = self.opciones();
        if self.comprimir {
            argumentos.push("-C".to_owned());
        }
        if self.mantener_viva {
            argumentos.extend(["-o".to_owned(), MANTENER_VIVA.to_owned()]);
        }
        argumentos.extend(self.tuneles.iter().flat_map(Tunel::opcion));
        let comando = self.comando.trim().trim_end_matches([';', ' ']);
        if comando.is_empty() {
            argumentos.push(self.destino.clone());
        } else {
            let comando = format!("{comando}{SIGUE_ABIERTA}");
            argumentos.extend(["-t".to_owned(), self.destino.clone(), comando]);
        }
        Perfil {
            nombre: self.nombre.clone(),
            programa: "ssh".to_owned(),
            argumentos,
            color: self.color.clone(),
            ..Perfil::default()
        }
    }

    /// Entra, agrega la llave pública a las autorizadas y deja abierta la sesión. Se puede repetir.
    pub fn perfil_de_instalacion(&self) -> Result<Perfil, String> {
        let ruta = PathBuf::from(format!("{}.pub", self.llave));
        let texto = std::fs::read_to_string(&ruta)
            .map_err(|e| format!("No se pudo leer {}: {e}", ruta.display()))?;
        let (tipo, datos) =
            llave_publica(&texto).ok_or("El archivo .pub no tiene una llave pública válida.")?;
        let sin_comando = Self {
            comando: String::new(),
            ..self.clone()
        };
        let mut perfil = sin_comando.perfil();
        // Hace falta una terminal aunque se mande una orden.
        perfil.argumentos.insert(0, "-t".to_owned());
        let llave = nombre_de_llave(&self.llave);
        let orden = orden_de_instalacion(tipo, datos, &llave, &nombre_del_equipo());
        perfil.argumentos.push(orden);
        Ok(perfil)
    }

    /// Entra y sale, sin poder escribir nada. No cambia nada
    /// en el servidor.
    pub fn probar(&self) -> Respuesta {
        let mut orden = Command::new("ssh");
        crate::pty::sin_ventana(&mut orden);
        orden
            .args(self.opciones_sin_preguntar())
            .args(["-o", "BatchMode=yes"])
            .args(["-o", "ConnectTimeout=6"])
            .args(["-o", "StrictHostKeyChecking=yes"])
            .args([self.destino.as_str(), "exit"])
            .stdin(Stdio::null());
        match orden.output() {
            Ok(salida) if salida.status.success() => {
                let texto = format!("«{}» entra sin pedir contraseña.", self.nombre);
                (Some(true), texto)
            }
            Ok(salida) => {
                let error = String::from_utf8_lossy(&salida.stderr);
                let rechazo = error.contains("Permission denied").then_some(false);
                (rechazo, format!("{}: {}", self.nombre, explicar(&error)))
            }
            Err(e) => (None, format!("No se pudo ejecutar ssh: {e}")),
        }
    }
}

pub(super) fn explicar(error: &str) -> &str {
    if error.contains("Permission denied") {
        "responde, pero no entra sola: pide contraseña o la clave de la llave."
    } else if error.contains("Host key verification failed") {
        "su huella no está confirmada o cambió. Conéctate para revisarla."
    } else if error.contains("timed out") {
        "no responde."
    } else if error.contains("Could not resolve hostname") {
        "no se encuentra ese servidor."
    } else if error.contains("refused") {
        "rechaza la conexión en ese puerto."
    } else {
        error
            .lines()
            .rfind(|l| !l.trim().is_empty())
            .unwrap_or("no se pudo entrar.")
    }
}

/// Tipo y datos de una llave pública, si solo llevan los caracteres esperados: van en una orden.
pub(super) fn llave_publica(texto: &str) -> Option<(&str, &str)> {
    let mut partes = texto.split_whitespace();
    let (tipo, datos) = (partes.next()?, partes.next()?);
    let tipo_valido = tipo
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-@.".contains(c));
    let datos_validos = datos.len() > 40
        && datos
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c));
    (tipo_valido && datos_validos && !tipo.starts_with('-')).then_some((tipo, datos))
}

/// Cómo se llama este equipo; vacío si no se sabe.
fn nombre_del_equipo() -> String {
    ["COMPUTERNAME", "HOSTNAME"]
        .iter()
        .find_map(|v| std::env::var(v).ok())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .unwrap_or_default()
}

/// Deja lo que se puede escribir en una orden sin que el shell lo interprete.
fn sin_signos(texto: &str) -> String {
    texto
        .trim()
        .chars()
        .take(40)
        .map(|c| match c {
            c if c.is_ascii_alphanumeric() || "._-".contains(c) => c,
            _ => '_',
        })
        .collect()
}

/// Va dentro de `sh` porque el shell del usuario puede ser otro, como fish. La línea que agrega
/// termina con el nombre de la llave y el de este equipo, para reconocerla después en el servidor.
fn orden_de_instalacion(tipo: &str, datos: &str, llave: &str, equipo: &str) -> String {
    let llave = sin_signos(llave);
    let mut comentario = format!("krust:{llave}");
    if !equipo.trim().is_empty() {
        comentario = format!("{comentario}@{}", sin_signos(equipo));
    }
    format!(
        "exec sh -c '\
         ( umask 077; f=\"$HOME/.ssh/authorized_keys\"; \
         mkdir -p \"$HOME/.ssh\" && touch \"$f\" || exit 1; \
         grep -qF \"{datos}\" \"$f\" && exit 3; \
         [ -z \"$(tail -c1 \"$f\")\" ] || echo >> \"$f\"; \
         echo \"{tipo} {datos} {comentario}\" >> \"$f\" ); \
         case $? in \
         0) echo \"Llave {llave} instalada. Si tiene clave, se pedirá al entrar.\";; \
         3) echo \"La llave {llave} ya estaba instalada.\";; \
         *) echo \"No se pudo instalar la llave {llave}.\";; esac; \
         exec \"${{SHELL:-/bin/sh}}\" -l'"
    )
}

pub(super) fn carpeta_ssh() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join(".ssh"))
}

/// La llave que Krust crea y usa para todos los servidores.
pub fn llave_de_krust() -> Option<PathBuf> {
    Some(carpeta_ssh()?.join("krust_ed25519"))
}

/// Llaves privadas de `~/.ssh` que tienen al lado su parte pública. No se leen.
pub fn llaves_del_equipo() -> Vec<PathBuf> {
    let mut llaves: Vec<PathBuf> = carpeta_ssh()
        .and_then(|carpeta| std::fs::read_dir(carpeta).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|r| r.extension().is_some_and(|e| e == "pub"))
        .map(|r| r.with_extension(""))
        .filter(|r| r.is_file())
        .collect();
    llaves.sort();
    llaves
}

/// Crea la llave de Krust si no existe. Va sin clave: se le puede poner después.
pub fn crear_llave() -> Result<PathBuf, String> {
    let ruta = llave_de_krust().ok_or("No se encontró la carpeta personal.")?;
    if ruta.is_file() {
        return Ok(ruta);
    }
    generar_llave(&ruta, "krust")?;
    Ok(ruta)
}

/// Crea una llave ED25519 sin clave en esa ruta, que debe estar libre.
pub(super) fn generar_llave(ruta: &Path, comentario: &str) -> Result<(), String> {
    if let Some(carpeta) = ruta.parent() {
        crear_carpeta(carpeta)
            .map_err(|e| format!("No se pudo crear {}: {e}", carpeta.display()))?;
    }
    let mut orden = Command::new("ssh-keygen");
    crate::pty::sin_ventana(&mut orden);
    let salida = orden
        .args(["-q", "-t", "ed25519", "-N", "", "-C", comentario, "-f"])
        .arg(ruta)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("No se pudo ejecutar ssh-keygen: {e}"))?;
    if salida.status.success() && ruta.is_file() {
        return dejar_solo_al_usuario(ruta);
    }
    let error = String::from_utf8_lossy(&salida.stderr);
    Err(format!("No se pudo crear la llave. {}", error.trim()))
}

/// `ssh` ignora una llave que otros usuarios pueden leer, y en Windows el archivo hereda los permisos
/// de su carpeta. En los demás sistemas `ssh-keygen` ya la deja bien.
pub(super) fn dejar_solo_al_usuario(ruta: &Path) -> Result<(), String> {
    if !cfg!(windows) {
        return Ok(());
    }
    let variable = |nombre| std::env::var(nombre).unwrap_or_default();
    let usuario = format!("{}\\{}", variable("USERDOMAIN"), variable("USERNAME"));
    let mut orden = Command::new("icacls");
    crate::pty::sin_ventana(&mut orden);
    let hecho = orden
        .arg(ruta)
        .args(["/inheritance:r", "/grant:r"])
        .arg(format!("{usuario}:F"))
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|s| s.status.success());
    if hecho {
        Ok(())
    } else {
        Err(format!(
            "La llave se creó, pero no se pudieron restringir sus permisos: {}",
            ruta.display()
        ))
    }
}

pub(super) fn crear_carpeta(carpeta: &Path) -> std::io::Result<()> {
    let mut constructor = std::fs::DirBuilder::new();
    constructor.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        constructor.mode(0o700);
    }
    constructor.create(carpeta)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn con_destino(texto: &str) -> Servidor {
        let mut servidor = Servidor::default();
        servidor.poner_destino(texto);
        servidor
    }

    #[test]
    fn entiende_el_destino_como_se_suele_pegar() {
        let leido = |texto: &str| {
            let s = con_destino(texto);
            (s.destino, s.puerto)
        };
        assert_eq!(leido(" ana@10.0.0.5 "), ("ana@10.0.0.5".into(), 0));
        assert_eq!(leido("ana@10.0.0.5:2222"), ("ana@10.0.0.5".into(), 2222));
        assert_eq!(leido("ssh -p 2200 ana@srv"), ("ana@srv".into(), 2200));
        assert_eq!(leido("ana@fe80::1"), ("ana@fe80::1".into(), 0));
    }

    #[test]
    fn un_destino_no_puede_ser_una_opcion_de_ssh() {
        for malo in [
            "",
            "ana@",
            "-oProxyCommand=calc",
            "ana@-oProxyCommand=calc",
            "@srv",
            "a b",
        ] {
            assert!(con_destino(malo).error_de_destino().is_some(), "{malo}");
        }
        assert_eq!(con_destino("ana@srv").error_de_destino(), None);
    }

    #[test]
    fn solo_una_llave_publica_bien_formada_llega_a_la_orden() {
        let datos = "A".repeat(68);
        let buena = format!("ssh-ed25519 {datos} ana@laptop\n");
        assert_eq!(llave_publica(&buena), Some(("ssh-ed25519", datos.as_str())));
        assert_eq!(
            llave_publica(&format!("ssh-ed25519 {datos}';reboot;'")),
            None
        );
        assert_eq!(llave_publica(&format!("$(reboot) {datos}")), None);
        assert_eq!(llave_publica("ssh-ed25519"), None);
    }

    #[test]
    fn un_perfil_de_ssh_se_convierte_y_dice_lo_que_no_pasa() {
        let perfil = |argumentos: &[&str]| Perfil {
            nombre: "Casa".into(),
            programa: "ssh".into(),
            argumentos: argumentos.iter().map(|a| (*a).to_owned()).collect(),
            ..Perfil::default()
        };
        let (s, sobran) = Servidor::desde_perfil(&perfil(&["-p", "2222", "-i", "C:/k", "ana@srv"]));
        assert_eq!((s.destino.as_str(), s.puerto), ("ana@srv", 2222));
        assert_eq!((s.llave.as_str(), sobran.len()), ("C:/k", 0));

        let (s, sobran) =
            Servidor::desde_perfil(&perfil(&["-t", "-L", "80:a:80", "-lana", "srv", "tmux"]));
        assert_eq!(s.destino, "ana@srv");
        assert_eq!((s.tuneles.len(), s.comando.as_str()), (1, "tmux"));
        assert!(sobran.is_empty(), "{sobran:?}");

        let (s, sobran) = Servidor::desde_perfil(&perfil(&[
            "-L",
            "127.0.0.1:80:a:80",
            "-J",
            "a,b",
            "-X",
            "srv",
        ]));
        assert!(s.tuneles.is_empty() && s.salto.is_empty());
        assert_eq!(sobran, ["-L", "127.0.0.1:80:a:80", "-J", "a,b", "-X"]);

        // Lo que va tras la orden es de ella.
        let (s, sobran) = Servidor::desde_perfil(&perfil(&["ana@srv", "top", "-p", "5"]));
        assert_eq!((s.destino.as_str(), s.puerto), ("ana@srv", 0));
        assert_eq!((s.comando.as_str(), sobran.len()), ("top -p 5", 0));

        // Lo que escribe Krust vuelve igual.
        let (otra, sobran) = Servidor::desde_perfil(
            &Servidor {
                llave: "k".into(),
                ..s
            }
            .perfil(),
        );
        assert_eq!((otra.llave.as_str(), sobran.len()), ("k", 0));
    }

    #[test]
    fn las_opciones_llegan_a_ssh_y_vuelven_igual() {
        let servidor = Servidor {
            destino: "ana@srv".into(),
            comando: "cd /srv && ls".into(),
            mantener_viva: true,
            comprimir: true,
            tuneles: vec![
                Tunel::de_opcion('L', "8080:localhost:80").unwrap(),
                Tunel::de_opcion('R', "9000:[::1]:3000").unwrap(),
                Tunel::de_opcion('D', "1080").unwrap(),
            ],
            ..Servidor::default()
        };
        assert_eq!(servidor.error_de_opciones(), None);
        let (vuelta, sobran) = Servidor::desde_perfil(&servidor.perfil());
        assert_eq!((vuelta, sobran.len()), (servidor.clone(), 0));

        // Las conexiones de prueba no abren los túneles ni ejecutan el comando.
        assert!(servidor.opciones_sin_preguntar().is_empty());
        for malo in ["0:a:80", "80:a", "80:a b:1", "80::1", "x:a:80", "80:a:0"] {
            assert_eq!(Tunel::de_opcion('L', malo), None, "{malo}");
        }
        // Se guarda y se lee igual.
        let texto = toml::to_string_pretty(&servidor).unwrap();
        assert_eq!(toml::from_str::<Servidor>(&texto).unwrap(), servidor);
    }

    #[test]
    fn el_salto_no_puede_cambiar_la_orden() {
        let con_salto = |salto: &str, llave: &str| Servidor {
            destino: "ana@srv".into(),
            salto: salto.into(),
            llave: llave.into(),
            ..Servidor::default()
        };
        let orden = |salto, llave| con_salto(salto, llave).orden_de_salto();
        let buena = orden("ana@puente:2200", "C:/mis llaves/50%").unwrap();
        let fin = " -i \"C:/mis llaves/50%%\" -p 2200 -W \"[%h]:%p\" ana@puente";
        assert!(buena.ends_with(fin), "{buena}");
        assert!(sin_preguntar(buena).contains(" -o BatchMode=yes "));
        for malo in [
            "a;calc",
            "-oProxyCommand=x",
            "a b",
            "$(x)",
            "a%h",
            "a,b",
            "a|b",
        ] {
            assert!(con_salto(malo, "").error_de_opciones().is_some(), "{malo}");
            assert_eq!(orden(malo, ""), None, "{malo}");
        }
        assert!(!orden("puente", "k$(x)").unwrap().contains("-i"));
    }

    #[test]
    fn el_nombre_de_la_llave_no_puede_cambiar_la_orden() {
        let orden = orden_de_instalacion("ssh-ed25519", "AAAA", "a'; reboot #\"$(x)", "mi pc\n");
        assert!(orden.contains("krust:a___reboot_____x_@mi_pc"), "{orden}");
        assert_eq!(orden.matches('\'').count(), 2);
    }
}
