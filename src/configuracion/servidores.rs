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
                    sobran.push(argumento.clone());
                    sobran.extend(argumentos.cloned());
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

    pub(super) fn opciones(&self) -> Vec<String> {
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
        opciones
    }

    pub fn perfil(&self) -> Perfil {
        let mut argumentos = self.opciones();
        argumentos.push(self.destino.clone());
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
        let mut perfil = self.perfil();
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
            .args(self.opciones())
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
        assert_eq!(sobran, ["-t", "-L", "80:a:80", "tmux"]);

        // Lo que va tras la orden es de ella.
        let (s, sobran) = Servidor::desde_perfil(&perfil(&["ana@srv", "top", "-p", "5"]));
        assert_eq!((s.destino.as_str(), s.puerto), ("ana@srv", 0));
        assert_eq!(sobran, ["top", "-p", "5"]);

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
    fn el_nombre_de_la_llave_no_puede_cambiar_la_orden() {
        let orden = orden_de_instalacion("ssh-ed25519", "AAAA", "a'; reboot #\"$(x)", "mi pc\n");
        assert!(orden.contains("krust:a___reboot_____x_@mi_pc"), "{orden}");
        assert_eq!(orden.matches('\'').count(), 2);
    }
}
