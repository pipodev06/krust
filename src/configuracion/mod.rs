//! Configuración del usuario: un archivo TOML en la carpeta de configuración del sistema.

pub mod envio;
pub mod importar;
pub mod llaves;
pub mod prompt;
pub mod remoto;
pub mod servidores;
pub mod ssh;

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::terminal::grilla::FormaCursor;
use servidores::Servidor;

/// Con qué habla una terminal.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Conexion {
    /// Un programa de este equipo, `ssh` incluido.
    #[default]
    Programa,
    Telnet,
    /// Un puerto serie: consolas de routers, placas y otros equipos.
    Serie,
}

impl Conexion {
    fn es_programa(&self) -> bool {
        *self == Self::Programa
    }
}

pub const PUERTO_TELNET: u16 = 23;
pub const VELOCIDAD_SERIE: u32 = 9_600;

fn es_cero<T: Default + PartialEq>(valor: &T) -> bool {
    *valor == T::default()
}

/// Una forma de abrir una terminal: qué programa lanzar y con qué opciones.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Perfil {
    pub nombre: String,
    /// Programa a lanzar; vacío usa el shell del sistema.
    pub programa: String,
    pub argumentos: Vec<String>,
    /// Carpeta inicial; vacío usa la carpeta personal.
    pub directorio: String,
    /// Color de la pestaña (`#rrggbb`); vacío no la marca. Útil para distinguir producción.
    pub color: String,
    /// Con `telnet` y `serie` no cuentan el programa, los argumentos ni la carpeta.
    #[serde(skip_serializing_if = "Conexion::es_programa")]
    pub conexion: Conexion,
    /// Servidor de telnet, o puerto serie (`COM3`, `/dev/ttyUSB0`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub destino: String,
    /// Puerto de telnet; 0 es el 23.
    #[serde(skip_serializing_if = "es_cero")]
    pub puerto: u16,
    /// Con el que se entra en telnet. Su contraseña la guarda Windows (`clave.rs`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub usuario: String,
    /// Baudios del puerto serie; 0 son 9600.
    #[serde(skip_serializing_if = "es_cero")]
    pub velocidad: u32,
    /// En telnet y serie, Retroceso envía Ctrl+H en vez de DEL. Sin elegir, solo en telnet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retroceso_ctrl_h: Option<bool>,
}

impl Perfil {
    pub fn envia_ctrl_h(&self) -> bool {
        match self.conexion {
            Conexion::Programa => false,
            Conexion::Telnet => self.retroceso_ctrl_h.unwrap_or(true),
            Conexion::Serie => self.retroceso_ctrl_h.unwrap_or(false),
        }
    }

    /// Una sesión abierta con `otro` es de este perfil. El color o la carpeta pudieron cambiar después.
    pub fn abre_lo_mismo(&self, otro: &Perfil) -> bool {
        self.nombre == otro.nombre
            && self.conexion == otro.conexion
            && self.programa == otro.programa
            && self.argumentos == otro.argumentos
            && self.destino == otro.destino
            && self.puerto == otro.puerto
    }

    /// Los perfiles que lanzan `ssh` ofrecen reconectar cuando la conexión se cae.
    pub fn es_ssh(&self) -> bool {
        self.conexion == Conexion::Programa
            && std::path::Path::new(self.programa.trim())
                .file_stem()
                .is_some_and(|n| n.eq_ignore_ascii_case("ssh"))
    }

    /// Al otro lado hay otro equipo: sus carpetas y archivos no son los de este.
    pub fn es_remoto(&self) -> bool {
        self.conexion != Conexion::Programa || self.es_ssh()
    }

    pub fn puerto_telnet(&self) -> u16 {
        if self.puerto == 0 {
            PUERTO_TELNET
        } else {
            self.puerto
        }
    }

    /// Con qué nombre se guarda su contraseña de telnet. Lleva el servidor: si se
    /// cambia en el archivo, la que había no se envía a otro equipo.
    pub fn nombre_de_clave(&self) -> String {
        format!(
            "Krust/telnet/{}@{}:{}",
            self.usuario.trim(),
            self.destino.trim().to_lowercase(),
            self.puerto_telnet()
        )
    }

    pub fn baudios(&self) -> u32 {
        if self.velocidad == 0 {
            VELOCIDAD_SERIE
        } else {
            self.velocidad
        }
    }

    fn detectado(nombre: &str, programa: &str, argumentos: &[&str]) -> Self {
        Self {
            nombre: nombre.to_owned(),
            programa: programa.to_owned(),
            argumentos: argumentos.iter().map(|a| (*a).to_owned()).collect(),
            ..Self::default()
        }
    }
}

/// Nombre del perfil que sale de `shell`.
pub const PERSONALIZADO: &str = "Personalizado";

/// Un perfil por cada host de `~/.ssh/config`, si `ssh` está instalado y el nombre no choca.
fn perfiles_ssh(existentes: &[Perfil]) -> Vec<Perfil> {
    let programa = if cfg!(windows) { "ssh.exe" } else { "ssh" };
    if crate::pty::buscar_en_path(programa).is_none() {
        return Vec::new();
    }
    ssh::hosts_del_equipo()
        .into_iter()
        .map(|host| Perfil::detectado(&format!("SSH · {host}"), "ssh", &[&host]))
        .filter(|p| !existentes.iter().any(|e| e.nombre == p.nombre))
        .collect()
}

/// La primera terminal de este equipo.
fn primera_local(perfiles: Vec<Perfil>) -> Option<Perfil> {
    perfiles.into_iter().find(|p| !p.es_remoto())
}

/// Orden que instala PowerShell 7 en Windows.
pub const INSTALAR_POWERSHELL: &str = "winget install Microsoft.PowerShell";

/// Es Windows y no está PowerShell 7, el shell recomendado.
pub fn falta_powershell_7() -> bool {
    cfg!(windows) && crate::pty::buscar_en_path("pwsh.exe").is_none()
}

/// Perfiles que existen en este equipo, buscados en el PATH y en sitios conocidos.
fn perfiles_detectados() -> Vec<Perfil> {
    use crate::pty::buscar_en_path;
    if !cfg!(windows) {
        return vec![Perfil::detectado("Shell", "", &[])];
    }
    let mut lista = Vec::new();
    if buscar_en_path("pwsh.exe").is_some() {
        lista.push(Perfil::detectado("PowerShell 7", "pwsh.exe", &[]));
    }
    if buscar_en_path("powershell.exe").is_some() {
        lista.push(Perfil::detectado(
            "Windows PowerShell",
            "powershell.exe",
            &[],
        ));
    }
    lista.push(Perfil::detectado("Símbolo del sistema", "cmd.exe", &[]));
    let git = std::env::var_os("ProgramFiles")
        .map(|p| PathBuf::from(p).join("Git").join("bin").join("bash.exe"));
    if let Some(ruta) = git.filter(|r| r.is_file()) {
        let programa = ruta.to_string_lossy().into_owned();
        lista.push(Perfil::detectado("Git Bash", &programa, &["--login", "-i"]));
    }
    if buscar_en_path("wsl.exe").is_some() {
        lista.push(Perfil::detectado("WSL", "wsl.exe", &[]));
    }
    lista
}

/// Colores sueltos (`#rrggbb`) que se aplican encima del esquema elegido. Vacío = sin cambio.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Colores {
    pub fondo: String,
    pub texto: String,
    pub primario: String,
    /// Los 16 colores ANSI, en orden (negro, rojo, verde, amarillo, azul, magenta, cian, blanco
    /// y sus versiones brillantes). Debe tener 16 o ninguno.
    pub ansi: Vec<String>,
}

/// Color (`#rrggbb`) de las pestañas propias de Krust. Vacío = como las demás.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct ColoresPestanas {
    pub ajustes: String,
    pub monitor: String,
    pub avisos: String,
    pub ssh: String,
}

impl Default for ColoresPestanas {
    fn default() -> Self {
        Self {
            ajustes: "#9b6bff".to_owned(),
            monitor: "#14b8a6".to_owned(),
            avisos: "#e85a9b".to_owned(),
            ssh: "#f0a030".to_owned(),
        }
    }
}

/// Color para lo que interesa en la salida, donde el programa no puso ninguno.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Resaltado {
    pub activo: bool,
    pub errores: bool,
    pub avisos: bool,
    /// Direcciones IP.
    pub direcciones: bool,
    pub palabras: Vec<Palabra>,
}

impl Default for Resaltado {
    fn default() -> Self {
        Self {
            activo: false,
            errores: true,
            avisos: true,
            direcciones: true,
            palabras: Vec::new(),
        }
    }
}

/// Una que elige el usuario. Puede ser una frase.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Palabra {
    pub texto: String,
    /// `#rrggbb`; vacío, el de acento.
    pub color: String,
}

/// Ancho de las pestañas: se ajustan al título o todas miden lo mismo.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum AnchoPestanas {
    #[default]
    Dinamico,
    Fijo,
}

/// Qué botones muestra la barra superior.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct Barra {
    pub buscar: bool,
    pub panel_lateral: bool,
    pub avisos: bool,
    pub monitor: bool,
    pub ajustes: bool,
}

impl Default for Barra {
    fn default() -> Self {
        Self {
            buscar: true,
            panel_lateral: true,
            avisos: true,
            monitor: true,
            ajustes: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum VistaLateral {
    Sesiones,
    Agentes,
    Archivos,
    Git,
    Perfiles,
}

impl VistaLateral {
    pub const TODAS: [Self; 5] = [
        Self::Sesiones,
        Self::Agentes,
        Self::Archivos,
        Self::Git,
        Self::Perfiles,
    ];

    pub fn nombre(self) -> &'static str {
        match self {
            Self::Sesiones => "Sesiones",
            Self::Agentes => "Agentes",
            Self::Archivos => "Archivos",
            Self::Git => "Git",
            Self::Perfiles => "Perfiles",
        }
    }
}

/// Cómo se ven los botones de la interfaz.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Botones {
    #[default]
    IconoYTexto,
    Icono,
    Texto,
}

/// Diseño de los indicadores del Monitor.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Indicadores {
    /// Medio círculo con aguja, como el de un auto.
    #[default]
    Tacometro,
    /// Fila de luces que se van encendiendo.
    Luces,
    /// La cifra en grande, del color de su estado.
    Numero,
}

/// Cómo se abre un perfil de la lista del panel lateral.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "kebab-case")]
pub enum AbrirPerfiles {
    #[default]
    UnClic,
    DobleClic,
}

/// Cuándo se quita de la lista un aviso. Los que no se vieron quedan siempre.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "kebab-case")]
pub enum QuitarAvisos {
    /// Una hora después de verlo.
    #[default]
    UnaHora,
    /// Al terminar de leerlo o ir a su terminal.
    AlAbrirlos,
    Nunca,
}

/// Dónde se abre un archivo para verlo.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum AbrirArchivos {
    /// Junto a la terminal.
    #[default]
    Panel,
    /// En su propia pestaña.
    Pestana,
}

/// Tamaño de botones, filas y textos de la interfaz. No cambia la terminal.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum TamanoInterfaz {
    Compacto,
    #[default]
    Normal,
    Comodo,
}

/// Qué tema usar: el del sistema o uno fijo.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Tema {
    #[default]
    Sistema,
    Oscuro,
    Claro,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Configuracion {
    pub tema: Tema,
    /// Esquema de colores: «krust» u otro con nombre (dracula, nord, gruvbox, ...).
    pub esquema: String,
    pub colores: Colores,
    pub colores_pestanas: ColoresPestanas,
    pub barra: Barra,
    /// Las que se ven en el panel lateral, en orden.
    pub vistas_laterales: Vec<VistaLateral>,
    pub botones: Botones,
    pub tamano_interfaz: TamanoInterfaz,
    pub indicadores: Indicadores,
    /// Tamaño de la fuente en puntos.
    pub tamano_fuente: f32,
    /// Forma del cursor cuando el programa no pide otra: bloque, barra o subrayado.
    pub cursor_forma: FormaCursor,
    pub cursor_parpadeo: bool,
    /// Espacio, en píxeles, entre el borde del panel y el texto.
    pub margen: f32,
    /// Alto de línea respecto del tamaño de la fuente (1.0 a 2.5).
    pub interlineado: f32,
    /// `dinamico`: cada pestaña mide lo que su título; `fijo`: todas miden `ancho_pestana`.
    pub ancho_pestanas: AnchoPestanas,
    /// Ancho de las pestañas fijas, en píxeles (80 a 400).
    pub ancho_pestana: f32,
    /// Ruta a un archivo `.ttf` u `.otf` monoespaciado; vacío usa la fuente incluida.
    pub fuente: String,
    /// Programa que se lanza en vez del shell por defecto; vacío usa el de siempre.
    pub shell: String,
    /// Perfiles propios. Uno con el nombre de un detectado lo reemplaza.
    pub perfiles: Vec<Perfil>,
    /// Perfiles detectados que no se ofrecen.
    pub perfiles_ocultos: Vec<String>,
    /// Servidores SSH agregados desde el panel lateral. Van después de los perfiles.
    pub servidores: Vec<Servidor>,
    /// Nombre del perfil que abre «nueva pestaña»; vacío o desconocido: el primero.
    pub perfil_predeterminado: String,
    /// Programa para abrir rutas con Ctrl+clic, con `{archivo}`, `{linea}` y `{columna}`.
    /// Vacío usa el programa asociado del sistema.
    pub editor: String,
    /// Las rutas de texto e imágenes se abren en un panel de Krust y no en el editor.
    pub visor: bool,
    pub abrir_archivos: AbrirArchivos,
    /// Preguntar antes de pegar un comando que parece peligroso.
    pub revisar_pegado: bool,
    /// Avisar si en un panel se lanza un programa que parece peligroso.
    pub vigilar_procesos: bool,
    /// Pide confirmación al cerrar si hay algo en uso (un programa corriendo, SSH, varios paneles).
    pub confirmar_cierre: bool,
    /// Programas por los que no hace falta preguntar, separados con comas: `msedge, node`.
    pub cerrar_sin_preguntar: String,
    /// Deja que los programas copien al portapapeles con OSC 52 (útil por SSH y en tmux).
    pub permitir_osc52: bool,
    /// Avisa con una notificación del sistema cuando un agente termina o pide permiso y Krust no
    /// está en primer plano.
    pub avisos: bool,
    /// Segundos desde los que un comando se considera largo y se avisa al terminar; 0 no avisa.
    pub aviso_de_comando: u32,
    pub quitar_avisos: QuitarAvisos,
    /// Busca versiones nuevas en GitHub una vez al día. No descarga nada por su cuenta.
    pub buscar_actualizaciones: bool,
    /// Al abrir, recupera las pestañas, paneles y carpetas de la vez anterior.
    pub restaurar_sesion: bool,
    /// Una pestaña nueva empieza en la carpeta de la actual, y no en la personal.
    pub misma_carpeta: bool,
    /// Muestra el panel lateral (sesiones y archivos) al iniciar.
    pub panel_lateral: bool,
    pub abrir_perfiles: AbrirPerfiles,
    /// Al cambiar el ancho de la ventana, vuelve a repartir las líneas largas.
    pub reflujo_lineas: bool,
    /// Agrega al menú de perfiles los hosts de `~/.ssh/config`.
    pub ssh_desde_config: bool,
    /// Atajos de teclado cambiados por el usuario: `acción = "ctrl+shift+t"`; vacío la desactiva.
    pub atajos: BTreeMap<String, String>,
    /// Hace que PowerShell y cmd avisen de la carpeta actual (se ve en el nombre de la pestaña).
    pub integracion_shell: bool,
    /// Usa el prompt de Starship en PowerShell, si está instalado. Vale solo dentro de Krust.
    pub usar_starship: bool,
    /// Prompt elegido en Ajustes, que reemplaza al `starship.toml` del usuario.
    pub prompt: prompt::Prompt,
    /// Líneas que se conservan en el historial.
    pub lineas_historial: usize,
    /// Dónde se guarda la salida de una terminal cuando se pide; vacía, en Descargas.
    pub carpeta_salida: String,
    pub resaltado: Resaltado,
}

impl Default for Configuracion {
    fn default() -> Self {
        Self {
            tema: Tema::Sistema,
            esquema: "krust".to_owned(),
            colores: Colores::default(),
            colores_pestanas: ColoresPestanas::default(),
            barra: Barra::default(),
            vistas_laterales: VistaLateral::TODAS.to_vec(),
            botones: Botones::default(),
            tamano_interfaz: TamanoInterfaz::default(),
            indicadores: Indicadores::default(),
            tamano_fuente: 14.0,
            cursor_forma: FormaCursor::Bloque,
            cursor_parpadeo: false,
            margen: 16.0,
            interlineado: 1.4,
            ancho_pestanas: AnchoPestanas::Dinamico,
            ancho_pestana: 160.0,
            fuente: String::new(),
            shell: String::new(),
            perfiles: Vec::new(),
            perfiles_ocultos: Vec::new(),
            perfil_predeterminado: String::new(),
            editor: String::new(),
            visor: true,
            abrir_archivos: AbrirArchivos::default(),
            revisar_pegado: true,
            vigilar_procesos: true,
            confirmar_cierre: true,
            cerrar_sin_preguntar: String::new(),
            permitir_osc52: true,
            avisos: true,
            aviso_de_comando: 30,
            quitar_avisos: QuitarAvisos::default(),
            buscar_actualizaciones: true,
            restaurar_sesion: true,
            misma_carpeta: false,
            panel_lateral: false,
            abrir_perfiles: AbrirPerfiles::default(),
            reflujo_lineas: true,
            ssh_desde_config: true,
            servidores: Vec::new(),
            atajos: BTreeMap::new(),
            integracion_shell: true,
            usar_starship: true,
            prompt: prompt::Prompt::default(),
            lineas_historial: crate::terminal::grilla::LIMITE_HISTORIAL,
            carpeta_salida: String::new(),
            resaltado: Resaltado::default(),
        }
    }
}

/// Límites que comparten el archivo y la pantalla de Ajustes.
pub const MAX_HISTORIAL: usize = 1_000_000;
pub const MAX_AVISO: u32 = 86_400;

const PLANTILLA: &str = "\
# Configuración de Krust. Los cambios se aplican al volver a abrir la aplicación, o enseguida
# si está abierta la pestaña de Ajustes. Todas las opciones, explicadas:
# https://github.com/pipodev06/krust/blob/main/CONFIGURACION.md

# \"sistema\", \"oscuro\" o \"claro\"
tema = \"sistema\"

# Esquema de colores: \"krust\", \"dracula\", \"nord\", \"gruvbox\", \"tokyo-night\",
# \"solarized-oscuro\" o \"solarized-claro\". Los que no son «krust» fijan el tema.
esquema = \"krust\"

# Botones: \"icono-y-texto\", \"icono\" o \"texto\"
botones = \"icono-y-texto\"

# Tamaño de la interfaz, sin contar la terminal: \"compacto\", \"normal\" o \"comodo\"
tamano_interfaz = \"normal\"

# Indicadores del Monitor: \"tacometro\", \"luces\" o \"numero\"
indicadores = \"tacometro\"

# Tamaño de la fuente (entre 8 y 48)
tamano_fuente = 14

# Cursor: \"bloque\", \"barra\" o \"subrayado\"; los programas pueden pedir otro.
cursor_forma = \"bloque\"
cursor_parpadeo = false

# Espacio entre el borde y el texto (px) y alto de línea (1.0 a 2.5)
margen = 16
interlineado = 1.4

# Pestañas: \"dinamico\" (ancho según el título) o \"fijo\" (todas de ancho_pestana px, 80 a 400)
ancho_pestanas = \"dinamico\"
ancho_pestana = 160

# Ruta a una fuente monoespaciada (.ttf u .otf). Vacío usa la fuente incluida.
# Ejemplo en Windows: \"C:/Windows/Fonts/CascadiaMono.ttf\"
fuente = \"\"

# Pedir confirmación al cerrar la ventana, una pestaña o un panel con algo en uso
confirmar_cierre = true

# Programas que se pueden cerrar sin preguntar, separados con comas. Ejemplo: \"msedge, node\"
cerrar_sin_preguntar = \"\"

# Dejar que los programas copien al portapapeles (OSC 52), por ejemplo desde tmux o por SSH
permitir_osc52 = true

# Notificación del sistema cuando un agente (Claude, Codex…) termina o pide permiso y Krust no
# está en primer plano
avisos = true

# Avisar también al terminar un comando que tardó al menos estos segundos. Con 0, no avisa
aviso_de_comando = 30

# Cuándo se quitan los avisos de la campana: \"una-hora\" después de verlos, \"al-abrirlos\" o \"nunca\"
quitar_avisos = \"una-hora\"

# Buscar versiones nuevas en GitHub una vez al día. No descarga nada sin preguntar
buscar_actualizaciones = true

# Al abrir, recuperar las pestañas, paneles y carpetas de la vez anterior (no la salida)
restaurar_sesion = true

# Empezar las pestañas nuevas en la carpeta de la actual, y no en la personal
misma_carpeta = false

# Mostrar al iniciar el panel lateral (sesiones y archivos); Ctrl+Mayús+B lo alterna
panel_lateral = false

# Vistas que muestra ese panel, en orden
vistas_laterales = [\"sesiones\", \"agentes\", \"archivos\", \"git\", \"perfiles\"]

# Los perfiles de ese panel se abren con \"un-clic\" o con \"doble-clic\"
abrir_perfiles = \"un-clic\"

# Al cambiar el ancho de la ventana, las líneas largas se vuelven a repartir
reflujo_lineas = true

# Con Ctrl+clic, ver los archivos de texto y las imágenes en un panel de Krust
visor = true

# Dónde se ven: en un \"panel\" junto a la terminal o en una \"pestana\" propia
abrir_archivos = \"panel\"

# Preguntar antes de pegar un comando que parece peligroso.
revisar_pegado = true

# Avisar si en una terminal se lanza un programa que parece peligroso.
vigilar_procesos = true

# Editor para las demás rutas, y para «Abrir con» en el visor. Vacío: el programa del sistema.
# Ejemplo: editor = \"code.cmd -g {archivo}:{linea}:{columna}\"
editor = \"\"

# Atajos de teclado: solo hace falta escribir los que cambian, por ejemplo
#   [atajos]
#   nueva_pestana = \"ctrl+alt+n\"
#   ajustes = \"\"        # vacío: sin atajo
# Los nombres están en la guía CONFIGURACION.md del repositorio. Teclas: letras, números, tab, izquierda, derecha, arriba,
# abajo, repag, avpag, mas, menos, coma, etc. Hace falta ctrl o alt.

# Perfiles de terminal (se ofrecen en el menú ▾ junto al «+»). Van después de
# los detectados en el equipo; con el nombre de uno de ellos, lo reemplaza. Los de
# perfiles_ocultos, como [\"WSL\"], no salen en los menús. Ejemplo:
#   [[perfiles]]
#   nombre = \"Mi shell\"
#   programa = \"pwsh.exe\"
#   argumentos = [\"-NoLogo\"]
#   directorio = \"D:/projects\"
#   color = \"#ef4444\"      # franja de color en la pestaña
# Los servidores SSH se agregan en el panel lateral, vista «Perfiles»; quedan en [[servidores]].
# Un servidor telnet (no cifra): conexion = \"telnet\", destino = \"192.168.1.1\", puerto = 23.
# Si al borrar aparece ^H o no borra, cambia retroceso_ctrl_h (true o false) en ese perfil.
# Un puerto serie: conexion = \"serie\", destino = \"COM3\", velocidad = 9600.
# Los hosts de ~/.ssh/config se agregan solos; desactívalo con ssh_desde_config = false.
ssh_desde_config = true
perfil_predeterminado = \"\"
perfiles_ocultos = []

# Programa a lanzar en lugar del shell por defecto. Vacío usa el de siempre.
shell = \"\"

# PowerShell y cmd avisan de la carpeta actual para mostrarla en la pestaña.
integracion_shell = true

# Prompt de Starship en PowerShell, si está instalado. Vale solo dentro de Krust: fuera manda tu
# perfil. Con false, Krust usa el prompt normal aunque tu perfil active Starship
usar_starship = true

# Prompt propio: se arma en Ajustes, sección Prompt, y queda aquí en [prompt]

# Líneas de historial que se conservan
lineas_historial = 10000

# Dónde se guarda la salida de una terminal cuando lo pides. Vacía: en Descargas
carpeta_salida = \"\"

# Dar color a errores, avisos, direcciones IP y tus palabras cuando el programa no trae colores
# [resaltado]
# activo = true
# errores = true
# avisos = true
# direcciones = true
# palabras = [{ texto = \"listo\", color = \"#3fb76b\" }]

# Botones de la barra superior. Los que se ocultan se siguen abriendo con su atajo
# [barra]
# buscar = true
# panel_lateral = true
# avisos = true
# monitor = true
# ajustes = true

# Color de las pestañas propias de Krust. Vacío: como las demás
# [colores_pestanas]
# ajustes = \"#9b6bff\"
# monitor = \"#14b8a6\"
# avisos = \"#e85a9b\"
# ssh = \"#f0a030\"

# Colores que se aplican encima del esquema. «ansi» lleva los 16 de la terminal, o ninguno
# [colores]
# fondo = \"#0e121b\"
# texto = \"#e8ebf2\"
# primario = \"#7d97ff\"
";

/// Si el archivo actual tiene un error, lo que se va a guardar parte de los valores por defecto:
/// se copia antes para que el usuario no pierda lo que había escrito.
fn apartar_si_esta_danada(ruta: &std::path::Path) -> Result<(), String> {
    let danada = std::fs::read_to_string(ruta)
        .is_ok_and(|texto| Configuracion::desde_texto(&texto).is_err());
    if danada {
        std::fs::copy(ruta, ruta.with_file_name("config-danada.toml"))
            .map_err(|e| format!("No se guardó: no se pudo copiar la configuración dañada: {e}"))?;
    }
    Ok(())
}

impl Configuracion {
    /// Los que hay sin configurar nada: el `shell` suelto, como «Personalizado», y los detectados.
    pub fn perfiles_del_equipo(&self) -> Vec<Perfil> {
        let shell = Some(self.shell.trim()).filter(|s| !s.is_empty());
        let mut lista: Vec<Perfil> = shell
            .map(|s| Perfil::detectado(PERSONALIZADO, s, &[]))
            .into_iter()
            .collect();
        lista.extend(perfiles_detectados());
        lista
    }

    /// Los propios en su orden, con los del equipo que falten en su sitio de siempre. Los ocultos
    /// solo salen con `todos`.
    fn perfiles_locales(&self, base: &[Perfil], todos: bool) -> Vec<Perfil> {
        let lugar_en_base = |p: &Perfil| {
            let puede = p.conexion == Conexion::Programa;
            base.iter().position(|b| puede && b.nombre == p.nombre)
        };
        let mut lista = self.perfiles.clone();
        for (i, perfil) in base.iter().enumerate() {
            if lista.iter().any(|p| p.nombre == perfil.nombre) {
                continue;
            }
            let anterior = (0..lista.len())
                .filter_map(|n| Some((lugar_en_base(&lista[n]).filter(|b| *b < i)?, n)))
                .max();
            let lugar = match anterior {
                Some((_, n)) => n + 1,
                None => lista
                    .iter()
                    .position(|p| lugar_en_base(p).is_some())
                    .or_else(|| (!lista.is_empty()).then_some(0))
                    .unwrap_or_default(),
            };
            lista.insert(lugar, perfil.clone());
        }
        if todos {
            return lista;
        }
        let ofrecidos: Vec<Perfil> = lista
            .iter()
            .filter(|p| lugar_en_base(p).is_none() || !self.perfiles_ocultos.contains(&p.nombre))
            .cloned()
            .collect();
        // Sin ninguno no se podría abrir una pestaña.
        if ofrecidos.is_empty() {
            lista
        } else {
            ofrecidos
        }
    }

    /// Pasa una lista completa, como se guardaba antes, a solo lo que cambió el usuario: se ofrecen
    /// los mismos perfiles y en el mismo orden.
    fn adaptar_perfiles(&mut self, base: &[Perfil]) {
        let falta = |b: &&Perfil| !self.perfiles.iter().any(|p| p.nombre == b.nombre);
        self.perfiles_ocultos = base
            .iter()
            .filter(falta)
            .map(|b| b.nombre.clone())
            .collect();
        let mut sin_copias = self.clone();
        sin_copias.perfiles.retain(|p| !base.contains(p));
        if sin_copias.perfiles_locales(base, false) == self.perfiles_locales(base, false) {
            *self = sin_copias;
        }
    }

    /// Guarda el cambio de un perfil del equipo que no tenía ninguno, sin moverlo de su lugar.
    /// Devuelve dónde quedó.
    pub fn cambiar_perfil_del_equipo(&mut self, base: &[Perfil], nuevo: Perfil) -> usize {
        let lugar = self
            .perfiles_locales(base, true)
            .iter()
            .take_while(|p| p.nombre != nuevo.nombre)
            .filter(|p| self.perfiles.contains(p))
            .count()
            .min(self.perfiles.len());
        self.perfiles.insert(lugar, nuevo);
        lugar
    }

    /// Perfiles de los menús: los del equipo, los propios y los servidores SSH.
    pub fn perfiles_disponibles(&self) -> Vec<Perfil> {
        self.con_servidores(self.perfiles_locales(&self.perfiles_del_equipo(), false))
    }

    /// También los ocultos: una sesión, un proyecto o `--perfil` los pueden nombrar.
    pub fn perfiles_conocidos(&self) -> Vec<Perfil> {
        self.con_servidores(self.perfiles_locales(&self.perfiles_del_equipo(), true))
    }

    fn con_servidores(&self, mut lista: Vec<Perfil>) -> Vec<Perfil> {
        for servidor in &self.servidores {
            if !lista.iter().any(|p| p.nombre == servidor.nombre) {
                lista.push(servidor.perfil());
            }
        }
        if self.ssh_desde_config {
            lista.extend(perfiles_ssh(&lista));
        }
        lista
    }

    /// El perfil de «nueva pestaña».
    pub fn perfil_por_defecto(&self) -> Perfil {
        let mut conocidos = self.perfiles_conocidos().into_iter();
        conocidos
            .find(|p| p.nombre == self.perfil_predeterminado)
            // Mejor una terminal de este equipo: la otra se conectaría sola al abrir Krust.
            .or_else(|| primera_local(self.perfiles_disponibles()))
            .or_else(|| primera_local(self.perfiles_conocidos()))
            .or_else(|| self.perfiles_disponibles().into_iter().next())
            .unwrap_or_default()
    }

    /// Perfil con ese nombre, sin distinguir mayúsculas.
    pub fn perfil_llamado(&self, nombre: &str) -> Option<Perfil> {
        let buscado = nombre.trim().to_lowercase();
        self.perfiles_conocidos()
            .into_iter()
            .find(|p| p.nombre.to_lowercase() == buscado)
    }

    /// Interpreta un texto TOML y deja los valores dentro de límites razonables.
    pub fn desde_texto(texto: &str) -> Result<Self, String> {
        let mut configuracion: Self =
            toml::from_str(texto).map_err(|e| format!("Configuración inválida: {e}"))?;
        configuracion.tamano_fuente = configuracion.tamano_fuente.clamp(8.0, 48.0);
        configuracion.margen = configuracion.margen.clamp(0.0, 64.0);
        configuracion.interlineado = configuracion.interlineado.clamp(1.0, 2.5);
        configuracion.ancho_pestana = configuracion.ancho_pestana.clamp(80.0, 400.0);
        configuracion.lineas_historial = configuracion.lineas_historial.min(MAX_HISTORIAL);
        configuracion.aviso_de_comando = configuracion.aviso_de_comando.min(MAX_AVISO);
        // Uno que no existe se veía como «krust», pero Ajustes creía que fijaba el tema.
        configuracion.esquema = configuracion.esquema.trim().to_lowercase();
        if !crate::interfaz::es_esquema(&configuracion.esquema) {
            configuracion.esquema = "krust".to_owned();
        }
        configuracion.prompt.completar();
        // Antes, tener perfiles propios quitaba los detectados.
        let antigua = !configuracion.perfiles.is_empty()
            && toml::from_str::<toml::Table>(texto)
                .is_ok_and(|t| !t.contains_key("perfiles_ocultos"));
        if antigua {
            let base = configuracion.perfiles_del_equipo();
            let propio = |p: &Perfil| p.nombre == PERSONALIZADO && !base.contains(p);
            // Ese perfil mandaba sobre `shell`: es uno más de los propios.
            if configuracion.perfiles.iter().any(propio) {
                configuracion.shell.clear();
            }
            let base = configuracion.perfiles_del_equipo();
            configuracion.adaptar_perfiles(&base);
        }
        let c = &configuracion.colores;
        for texto in [&c.fondo, &c.texto, &c.primario].into_iter().chain(&c.ansi) {
            if !texto.is_empty() && !crate::interfaz::es_color_valido(texto) {
                return Err(format!(
                    "Configuración inválida: el color «{texto}» debe ser como #1a2b3c."
                ));
            }
        }
        let vistas = &mut configuracion.vistas_laterales;
        let mut vistas_unicas = Vec::new();
        for vista in vistas.drain(..) {
            if !vistas_unicas.contains(&vista) {
                vistas_unicas.push(vista);
            }
        }
        *vistas = if vistas_unicas.is_empty() {
            VistaLateral::TODAS.to_vec()
        } else {
            vistas_unicas
        };
        let p = &configuracion.colores_pestanas;
        for texto in [&p.ajustes, &p.monitor, &p.avisos, &p.ssh] {
            if !texto.is_empty() && !crate::interfaz::es_color_valido(texto) {
                return Err(format!(
                    "Configuración inválida: el color de pestaña «{texto}» debe ser como #1a2b3c."
                ));
            }
        }
        for palabra in &configuracion.resaltado.palabras {
            let color = &palabra.color;
            if !color.is_empty() && !crate::interfaz::es_color_valido(color) {
                return Err(format!(
                    "Configuración inválida: el color «{color}» de la palabra «{}» no es #rrggbb.",
                    palabra.texto
                ));
            }
        }
        let p = &configuracion.prompt;
        for texto in p.piezas.iter().map(|p| &p.color).chain([&p.color_simbolo]) {
            if !crate::interfaz::es_color_valido(texto) {
                return Err(format!(
                    "Configuración inválida: el color «{texto}» del prompt debe ser como #1a2b3c."
                ));
            }
        }
        crate::interfaz::validar_atajos(&configuracion.atajos)?;
        for perfil in &configuracion.perfiles {
            if !perfil.color.is_empty() && !crate::interfaz::es_color_valido(&perfil.color) {
                return Err(format!(
                    "Configuración inválida: el color «{}» del perfil «{}» no es #rrggbb.",
                    perfil.color, perfil.nombre
                ));
            }
        }
        for servidor in &configuracion.servidores {
            let error = servidor.error_de_destino();
            if let Some(error) = error.or_else(|| servidor.error_de_opciones()) {
                return Err(format!(
                    "Configuración inválida: servidor «{}». {error}",
                    servidor.nombre
                ));
            }
            if !servidor.color.is_empty() && !crate::interfaz::es_color_valido(&servidor.color) {
                return Err(format!(
                    "Configuración inválida: el color «{}» del servidor «{}» no es #rrggbb.",
                    servidor.color, servidor.nombre
                ));
            }
        }
        if !c.ansi.is_empty() && c.ansi.len() != 16 {
            return Err("Configuración inválida: «ansi» debe tener 16 colores.".to_owned());
        }
        Ok(configuracion)
    }

    /// Escribe la configuración en el archivo del usuario.
    pub fn guardar(&self) -> Result<(), String> {
        let ruta = Self::ruta().ok_or("No se encontró la carpeta de configuración.")?;
        if let Some(carpeta) = ruta.parent() {
            std::fs::create_dir_all(carpeta)
                .map_err(|e| format!("No se pudo crear la carpeta de configuración: {e}"))?;
        }
        let cuerpo = toml::to_string_pretty(self)
            .map_err(|e| format!("No se pudo preparar la configuración: {e}"))?;
        let texto = format!("# Configuración de Krust.\n\n{cuerpo}");
        apartar_si_esta_danada(&ruta)?;
        // Se escribe aparte y se cambia de nombre: un corte a medias no daña la anterior.
        let temporal = ruta.with_extension("toml.tmp");
        std::fs::write(&temporal, texto)
            .and_then(|()| std::fs::rename(&temporal, &ruta))
            .map_err(|e| format!("No se pudo guardar la configuración: {e}"))?;
        self.prompt.escribir()
    }

    /// Ruta del archivo: `<carpeta de configuración>/krust/config.toml`.
    pub fn ruta() -> Option<PathBuf> {
        // Permite probar con otro archivo sin tocar el del usuario.
        if let Some(ruta) = std::env::var_os("KRUST_CONFIG") {
            return Some(PathBuf::from(ruta));
        }
        let base = dirs::config_dir()?;
        Some(base.join("krust").join("config.toml"))
    }

    /// Abre `config.toml` con el programa que el sistema tenga asociado.
    pub fn abrir_en_editor() -> Result<(), String> {
        let ruta = Self::ruta().ok_or("No se encontró la carpeta de configuración.")?;
        if !ruta.exists() {
            Self::default().guardar()?;
        }
        let mut orden = if cfg!(windows) {
            let mut o = std::process::Command::new("cmd");
            o.args(["/C", "start", ""]);
            crate::pty::sin_ventana(&mut o);
            o
        } else if cfg!(target_os = "macos") {
            std::process::Command::new("open")
        } else {
            std::process::Command::new("xdg-open")
        };
        orden
            .arg(&ruta)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("No se pudo abrir el archivo de configuración: {e}"))
    }

    /// Lee la configuración. Si el archivo no existe lo crea con valores comentados;
    /// si no se puede leer o está mal escrito, usa los valores por defecto y avisa.
    pub fn cargar() -> (Self, Option<String>) {
        let Some(ruta) = Self::ruta() else {
            return (Self::default(), None);
        };
        match std::fs::read_to_string(&ruta) {
            Ok(texto) => match Self::desde_texto(&texto) {
                Ok(configuracion) => {
                    // Por si se editó a mano o el archivo del prompt se borró.
                    let aviso = configuracion.prompt.escribir().err();
                    (configuracion, aviso)
                }
                Err(error) => (Self::default(), Some(error)),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if let Some(carpeta) = ruta.parent() {
                    let _ = std::fs::create_dir_all(carpeta);
                }
                let _ = std::fs::write(&ruta, PLANTILLA);
                (Self::default(), None)
            }
            Err(e) => (
                Self::default(),
                Some(format!("No se pudo leer la configuración: {e}")),
            ),
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// La guía dice cada opción con su valor por defecto.
    #[test]
    fn la_guia_explica_todas_las_opciones() {
        let guia = include_str!("../../CONFIGURACION.md");
        let falta = |tabla: &str, clave: &str, valor: &toml::Value| {
            let seccion = match tabla {
                "" => guia,
                tabla => guia.split(&format!("### `[{tabla}]`")).nth(1).unwrap(),
            };
            let valor = match valor {
                toml::Value::Float(f) => (*f as f32).to_string(),
                otro => otro.to_string(),
            };
            let fila = format!("| `{clave}` | `{valor}` |");
            (!seccion.contains(&fila)).then(|| format!("[{tabla}] {fila}"))
        };
        let valores = toml::Table::try_from(Configuracion::default()).unwrap();
        let mut faltan = Vec::new();
        for (clave, valor) in &valores {
            match valor {
                toml::Value::Table(tabla) => {
                    let sueltas = tabla.iter().filter(|(c, _)| *c != "piezas");
                    faltan.extend(sueltas.filter_map(|(c, v)| falta(clave, c, v)));
                }
                _ => faltan.extend(falta("", clave, valor)),
            }
        }
        assert!(faltan.is_empty(), "{}", faltan.join("\n"));
    }

    #[test]
    fn la_plantilla_es_valida_y_equivale_a_los_valores_por_defecto() {
        assert_eq!(
            Configuracion::desde_texto(PLANTILLA).unwrap(),
            Configuracion::default()
        );
    }

    #[test]
    fn los_campos_ausentes_usan_el_valor_por_defecto() {
        let c = Configuracion::desde_texto("tema = \"claro\"").unwrap();
        assert_eq!(c.tema, Tema::Claro);
        assert_eq!(c.tamano_fuente, 14.0);
    }

    #[test]
    fn el_esquema_se_reconoce_sin_importar_mayusculas() {
        let c = Configuracion::desde_texto("esquema = \"Dracula\"").unwrap();
        assert_eq!(c.esquema, "dracula");
        let c = Configuracion::desde_texto("esquema = \"dracul\"").unwrap();
        assert_eq!(c.esquema, "krust");
    }

    #[test]
    fn el_tamano_de_fuente_se_limita() {
        let c = Configuracion::desde_texto("tamano_fuente = 400").unwrap();
        assert_eq!(c.tamano_fuente, 48.0);
    }

    #[test]
    fn los_colores_propios_se_validan() {
        let c = Configuracion::desde_texto("[colores]\nfondo = \"#101418\"").unwrap();
        assert_eq!(c.colores.fondo, "#101418");
        assert!(Configuracion::desde_texto("[colores]\nfondo = \"rojo\"").is_err());
        assert!(Configuracion::desde_texto("[colores]\nansi = [\"#000000\"]").is_err());
    }

    #[test]
    fn las_vistas_del_panel_no_se_repiten_y_nunca_faltan_todas() {
        let c = Configuracion::desde_texto("vistas_laterales = [\"git\", \"sesiones\", \"git\"]");
        let vistas = [VistaLateral::Git, VistaLateral::Sesiones];
        assert_eq!(c.unwrap().vistas_laterales, vistas);
        let c = Configuracion::desde_texto("vistas_laterales = []").unwrap();
        assert_eq!(c.vistas_laterales, VistaLateral::TODAS);
    }

    #[test]
    fn los_colores_de_pestana_se_validan_y_se_pueden_quitar() {
        let c = Configuracion::desde_texto("[colores_pestanas]\nmonitor = \"\"").unwrap();
        assert!(c.colores_pestanas.monitor.is_empty());
        assert!(!c.colores_pestanas.ajustes.is_empty());
        assert!(Configuracion::desde_texto("[colores_pestanas]\navisos = \"rojo\"").is_err());
    }

    #[test]
    fn la_configuracion_guardada_se_lee_igual() {
        let c = Configuracion {
            esquema: "nord".into(),
            colores: Colores {
                primario: "#88c0d0".into(),
                ..Colores::default()
            },
            ..Configuracion::default()
        };
        let texto = toml::to_string_pretty(&c).unwrap();
        assert_eq!(Configuracion::desde_texto(&texto).unwrap(), c);
    }

    #[test]
    fn los_perfiles_propios_mandan_y_el_predeterminado_se_elige_por_nombre() {
        let texto = "ssh_desde_config = false\nperfil_predeterminado = \"B\"\n\
            [[perfiles]]\nnombre = \"A\"\nprograma = \"a.exe\"\n\
            [[perfiles]]\nnombre = \"B\"\nprograma = \"b.exe\"\nargumentos = [\"-x\"]\n";
        let c = Configuracion::desde_texto(texto).unwrap();
        assert_eq!(c.perfiles_disponibles().len(), 2);
        let defecto = c.perfil_por_defecto();
        assert_eq!(defecto.programa, "b.exe");
        assert_eq!(defecto.argumentos, ["-x"]);
        // Un nombre desconocido cae en el primero.
        let c = Configuracion::desde_texto(&texto.replace("\"B\"\n[[", "\"Z\"\n[[")).unwrap();
        assert_eq!(c.perfil_por_defecto().nombre, "A");
    }

    #[test]
    fn perfil_ssh_y_color_se_reconocen() {
        let texto = "ssh_desde_config = false\n[[perfiles]]\nnombre = \"Prod\"\nprograma = \"C:/Windows/System32/OpenSSH/ssh.exe\"\nargumentos = [\"ana@srv\"]\ncolor = \"#ef4444\"\n[[perfiles]]\nnombre = \"Local\"\nprograma = \"pwsh.exe\"\n";
        let c = Configuracion::desde_texto(texto).unwrap();
        let lista = c.perfiles_disponibles();
        assert!(lista[0].es_ssh());
        assert!(!lista[1].es_ssh());
        assert_eq!(lista.len(), 2, "sin ssh_desde_config no se agregan hosts");
        let malo = texto.replace("#ef4444", "rojo");
        assert!(Configuracion::desde_texto(&malo).is_err());
    }

    #[test]
    fn los_perfiles_de_conexion_se_guardan_y_los_de_programa_no_ganan_campos() {
        let texto = "ssh_desde_config = false\n[[perfiles]]\nnombre = \"Router\"\nconexion = \"telnet\"\n\
            destino = \"10.0.0.1\"\n[[perfiles]]\nnombre = \"Local\"\nprograma = \"pwsh.exe\"\n";
        let c = Configuracion::desde_texto(texto).unwrap();
        assert!(c.perfiles[0].es_remoto() && !c.perfiles[0].es_ssh());
        assert_eq!(c.perfiles[0].puerto_telnet(), 23);
        assert!(!c.perfiles[1].es_remoto());
        let guardado = toml::to_string_pretty(&c).unwrap();
        assert_eq!(Configuracion::desde_texto(&guardado).unwrap(), c);
        assert_eq!(guardado.matches("conexion").count(), 1);
    }

    #[test]
    fn los_perfiles_propios_conviven_con_los_del_equipo() {
        let nombres = |c: &Configuracion, base: &[Perfil]| -> String {
            let lista = c.perfiles_locales(base, false);
            lista.iter().map(|p| p.nombre.as_str()).collect()
        };
        let perfil = |nombre: &str| Perfil::detectado(nombre, "x.exe", &[]);
        let base = [perfil("A"), perfil("B"), perfil("C")];
        let mut c = Configuracion {
            perfiles: vec![perfil("Z")],
            ..Configuracion::default()
        };
        assert_eq!(nombres(&c, &base), "ABCZ");
        // Cambiar uno no lo mueve.
        for nombre in ["C", "A"] {
            let mut cambiado = perfil(nombre);
            cambiado.argumentos.push("-x".to_owned());
            c.cambiar_perfil_del_equipo(&base, cambiado);
            assert_eq!(nombres(&c, &base), "ABCZ");
        }
        assert_eq!(c.perfiles_locales(&base, false)[2].argumentos, ["-x"]);
        c.perfiles_ocultos = vec!["B".to_owned(), "C".to_owned()];
        assert_eq!(nombres(&c, &base), "AZ");
        assert_eq!(c.perfiles_locales(&base, true).len(), 4);
        // Una conexión con el nombre de uno oculto es otra cosa: se ofrece.
        c.perfiles.push(Perfil {
            conexion: Conexion::Telnet,
            ..perfil("B")
        });
        assert_eq!(nombres(&c, &base), "AZB");
    }

    #[test]
    fn un_perfil_agregado_a_la_plantilla_no_oculta_los_del_equipo() {
        let texto = format!("{PLANTILLA}\n[[perfiles]]\nnombre = \"Mío\"\nprograma = \"x\"\n");
        let c = Configuracion::desde_texto(&texto).unwrap();
        assert!(c.perfiles_ocultos.is_empty());
        assert_eq!(c.perfiles.len(), 1);
    }

    #[test]
    fn una_lista_de_perfiles_antigua_se_ofrece_igual() {
        let perfil = |nombre: &str| Perfil::detectado(nombre, "x.exe", &[]);
        let base = [perfil("A"), perfil("B"), perfil("C")];
        for (antes, quedan, ocultos) in [
            // Copias sin cambios: vuelven a seguir al equipo.
            ("ABC", "", ""),
            ("ABCZ", "Z", ""),
            ("AZ", "Z", "BC"),
            // Con otro orden se conservan.
            ("CABZ", "CABZ", ""),
        ] {
            let letra = |c: char| perfil(&c.to_string());
            let mut c = Configuracion {
                perfiles: antes.chars().map(letra).collect(),
                ..Configuracion::default()
            };
            c.adaptar_perfiles(&base);
            let unir = |l: &[Perfil]| l.iter().map(|p| p.nombre.as_str()).collect::<String>();
            assert_eq!(unir(&c.perfiles_locales(&base, false)), antes);
            assert_eq!(unir(&c.perfiles), quedan);
            assert_eq!(c.perfiles_ocultos.concat(), ocultos);
        }
    }

    #[test]
    fn el_shell_suelto_va_primero_como_personalizado() {
        let c = Configuracion::desde_texto("shell = \"mi.exe\"").unwrap();
        let lista = c.perfiles_disponibles();
        assert_eq!(lista[0].nombre, "Personalizado");
        assert_eq!(lista[0].programa, "mi.exe");
        assert!(lista.len() > 1);
    }

    #[test]
    fn una_configuracion_danada_se_copia_antes_de_sobrescribirla() {
        let carpeta = std::env::temp_dir().join(format!("krust_config_{}", std::process::id()));
        std::fs::create_dir_all(&carpeta).unwrap();
        let ruta = carpeta.join("config.toml");
        let copia = carpeta.join("config-danada.toml");
        std::fs::write(&ruta, "tema = \"claro\"").unwrap();
        apartar_si_esta_danada(&ruta).unwrap();
        assert!(!copia.exists());
        std::fs::write(&ruta, "tema = \"verde\"").unwrap();
        apartar_si_esta_danada(&ruta).unwrap();
        assert_eq!(std::fs::read_to_string(copia).unwrap(), "tema = \"verde\"");
        std::fs::remove_dir_all(carpeta).ok();
    }

    #[test]
    fn un_valor_incorrecto_da_error_en_espanol() {
        let error = Configuracion::desde_texto("tema = \"verde\"").unwrap_err();
        assert!(error.starts_with("Configuración inválida"));
    }
}
