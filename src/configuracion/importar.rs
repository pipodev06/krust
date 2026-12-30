//! Conexiones guardadas en PuTTY y MobaXterm, para traerlas a Krust. Solo se leen las sesiones: sus
//! contraseñas no se miran ni se importan.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::servidores::{Servidor, TipoDeTunel, Tunel};
use super::{Conexion, Configuracion, PUERTO_TELNET, Perfil};
use crate::proyectos::limpiar_nombre;

const PUERTO_SSH: u16 = super::servidores::PUERTO_SSH;
/// Un archivo de sesiones mayor no es tal.
const MAX_ARCHIVO: u64 = 16 * 1024 * 1024;

#[derive(Clone, PartialEq, Debug)]
pub enum Que {
    Servidor(Servidor),
    /// Telnet o puerto serie.
    Perfil(Perfil),
}

impl Que {
    pub fn nombre(&self) -> &str {
        match self {
            Self::Servidor(s) => &s.nombre,
            Self::Perfil(p) => &p.nombre,
        }
    }

    /// «SSH · ana@10.0.0.5:2222».
    pub fn resumen(&self) -> String {
        let con_puerto = |destino: &str, puerto: u16| match puerto {
            0 => destino.to_owned(),
            puerto => format!("{destino}:{puerto}"),
        };
        match self {
            Self::Servidor(s) => format!("SSH · {}", con_puerto(&s.destino, s.puerto)),
            Self::Perfil(p) if p.conexion == Conexion::Telnet => {
                format!("Telnet · {}", con_puerto(&p.destino, p.puerto))
            }
            Self::Perfil(p) => format!("Serie · {}, {} baudios", p.destino, p.baudios()),
        }
    }

    /// Ya hay una conexión al mismo sitio.
    pub fn ya_esta(&self, configuracion: &Configuracion) -> bool {
        let igual = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
        match self {
            Self::Servidor(nuevo) => {
                let puerto = |s: &Servidor| if s.puerto == 0 { PUERTO_SSH } else { s.puerto };
                let mut servidores = configuracion.servidores.iter();
                servidores.any(|s| igual(&s.destino, &nuevo.destino) && puerto(s) == puerto(nuevo))
            }
            Self::Perfil(nuevo) => configuracion.perfiles.iter().any(|p| {
                p.conexion == nuevo.conexion
                    && igual(&p.destino, &nuevo.destino)
                    && igual(&p.usuario, &nuevo.usuario)
                    && (p.conexion != Conexion::Telnet
                        || p.puerto_telnet() == nuevo.puerto_telnet())
            }),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Encontrada {
    pub que: Que,
    /// Lo que tenía y no se trae, o hay que revisar.
    pub notas: Vec<&'static str>,
}

/// Lo que se encontró en un sitio.
#[derive(Default, PartialEq, Debug)]
pub struct Lectura {
    pub origen: String,
    pub encontradas: Vec<Encontrada>,
    /// Sesiones que Krust no abre (RDP, VNC…) o con datos que no se entienden.
    pub omitidas: usize,
}

impl Lectura {
    fn nueva(origen: String) -> Self {
        Self {
            origen,
            ..Self::default()
        }
    }

    /// La revisa y la suma, o la cuenta como omitida.
    fn agregar(&mut self, mut que: Que, mut notas: Vec<&'static str>) {
        let sirve = match &mut que {
            Que::Servidor(s) => {
                if s.nombre.is_empty() {
                    s.nombre.clone_from(&s.destino);
                }
                if s.puerto == PUERTO_SSH {
                    s.puerto = 0;
                }
                if !s.llave.is_empty() {
                    let ruta = Path::new(&s.llave);
                    if ruta
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("ppk"))
                    {
                        s.llave.clear();
                        notas
                            .push("Su llave .ppk es de PuTTY: conviértela a OpenSSH con PuTTYgen.");
                    } else if crate::interfaz::es_de_red(ruta) || !ruta.is_file() {
                        s.llave.clear();
                        notas.push("No se encontró su llave: elígela al editarlo.");
                    }
                }
                s.error_de_destino().is_none() && s.error_de_opciones().is_none()
            }
            Que::Perfil(p) => {
                if p.nombre.is_empty() {
                    p.nombre.clone_from(&p.destino);
                }
                if p.conexion == Conexion::Telnet && p.puerto == PUERTO_TELNET {
                    p.puerto = 0;
                }
                let raro = |c: char| c.is_whitespace() || c.is_control();
                !p.destino.is_empty() && !p.destino.starts_with('-') && !p.destino.contains(raro)
            }
        };
        if sirve {
            self.encontradas.push(Encontrada { que, notas });
        } else {
            self.omitidas += 1;
        }
    }

    fn si_hay_algo(self) -> Option<Self> {
        (!self.encontradas.is_empty() || self.omitidas > 0).then_some(self)
    }
}

/// Lo que hay en este equipo.
pub fn buscar() -> Vec<Lectura> {
    let mut lecturas = Vec::new();
    let sesiones = putty_instalado();
    lecturas.extend(leer_putty("PuTTY".to_owned(), sesiones).si_hay_algo());
    let mut vistos: Vec<PathBuf> = Vec::new();
    for carpeta in [dirs::config_dir(), dirs::document_dir()]
        .into_iter()
        .flatten()
    {
        let ruta = carpeta.join("MobaXterm").join("MobaXterm.ini");
        if ruta.is_file() && !vistos.contains(&ruta) {
            if let Ok(lectura) = leer_archivo(&ruta) {
                lecturas.extend(lectura.si_hay_algo());
            }
            vistos.push(ruta);
        }
    }
    lecturas
}

/// Un archivo de MobaXterm (`.ini`, `.mxtsessions`) o las sesiones de PuTTY exportadas (`.reg`).
pub fn leer_archivo(ruta: &Path) -> Result<Lectura, String> {
    let error = |e: std::io::Error| format!("No se pudo leer {}: {e}", ruta.display());
    let datos = std::fs::metadata(ruta).map_err(error)?;
    if !datos.is_file() || datos.len() > MAX_ARCHIVO {
        return Err(format!("{} no es un archivo de sesiones.", ruta.display()));
    }
    let texto = en_texto(&std::fs::read(ruta).map_err(error)?);
    let nombre = ruta
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if texto.contains(SESIONES_DE_PUTTY) {
        return Ok(leer_putty(format!("PuTTY ({nombre})"), de_registro(&texto)));
    }
    if texto.lines().any(|l| l.starts_with("[Bookmarks")) {
        return Ok(leer_mobaxterm(format!("MobaXterm ({nombre})"), &texto));
    }
    Err(format!(
        "{nombre} no tiene sesiones de MobaXterm ni de PuTTY."
    ))
}

/// Las agrega sin repetir nombres. Devuelve cuántas.
pub fn agregar(configuracion: &mut Configuracion, elegidas: Vec<Que>) -> usize {
    let conocidos = configuracion.perfiles_conocidos();
    let mut ocupados: Vec<String> = conocidos.into_iter().map(|p| p.nombre).collect();
    ocupados.extend(configuracion.servidores.iter().map(|s| s.nombre.clone()));
    let cuantas = elegidas.len();
    for que in elegidas {
        let nombre = nombre_libre(que.nombre(), &ocupados);
        ocupados.push(nombre.clone());
        match que {
            Que::Servidor(s) => configuracion.servidores.push(Servidor { nombre, ..s }),
            Que::Perfil(p) => configuracion.perfiles.push(Perfil { nombre, ..p }),
        }
    }
    cuantas
}

fn nombre_libre(nombre: &str, ocupados: &[String]) -> String {
    let libre = |n: &str| {
        !ocupados
            .iter()
            .any(|o| crate::proyectos::mismo_nombre(o, n))
    };
    if libre(nombre) {
        return nombre.to_owned();
    }
    (2..)
        .map(|n| format!("{nombre} ({n})"))
        .find(|n| libre(n))
        .unwrap_or_default()
}

fn nombre_limpio(texto: &str) -> String {
    let sin_control: String = texto.chars().filter(|c| !c.is_control()).collect();
    limpiar_nombre(&sin_control)
}

// --- Texto ---

/// UTF-16 con su marca, UTF-8 o, como escriben estos programas, Windows-1252.
fn en_texto(bytes: &[u8]) -> String {
    if let Some(resto) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let (pares, _) = resto.as_chunks::<2>();
        let unidades: Vec<u16> = pares.iter().map(|p| u16::from_le_bytes(*p)).collect();
        return String::from_utf16_lossy(&unidades);
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(texto) => texto.to_owned(),
        Err(_) => bytes.iter().map(|b| de_1252(*b)).collect(),
    }
}

fn de_1252(byte: u8) -> char {
    const ALTOS: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9f => ALTOS[usize::from(byte - 0x80)],
        otro => char::from(otro),
    }
}

// --- PuTTY ---

const SESIONES_DE_PUTTY: &str = "\\Software\\SimonTatham\\PuTTY\\Sessions\\";

type Valores = HashMap<String, String>;

/// Los caracteres especiales del nombre de una sesión van como `%20`.
fn nombre_de_putty(codificado: &str) -> String {
    let bytes = codificado.as_bytes();
    let mut salida = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = codificado.get(i + 1..i + 3);
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(byte) if bytes[i] == b'%' => {
                salida.push(byte);
                i += 3;
            }
            _ => {
                salida.push(bytes[i]);
                i += 1;
            }
        }
    }
    en_texto(&salida)
}

/// Un archivo `.reg`: solo textos y números, que es lo que hace falta.
fn de_registro(texto: &str) -> Vec<(String, Valores)> {
    let mut sesiones: Vec<(String, Valores)> = Vec::new();
    let mut dentro = false;
    for linea in texto.lines().map(str::trim) {
        if let Some(clave) = linea.strip_prefix('[') {
            let clave = clave.trim_end_matches(']');
            let nombre = clave.split_once(SESIONES_DE_PUTTY).map(|(_, n)| n);
            dentro = !clave.starts_with('-') && nombre.is_some();
            if let Some(nombre) = nombre.filter(|_| dentro) {
                sesiones.push((nombre.to_owned(), Valores::new()));
            }
            continue;
        }
        let Some((_, valores)) = sesiones.last_mut().filter(|_| dentro) else {
            continue;
        };
        let Some((clave, valor)) = linea.strip_prefix('"').and_then(|l| l.split_once("\"=")) else {
            continue;
        };
        let valor = if let Some(numero) = valor.strip_prefix("dword:") {
            u32::from_str_radix(numero, 16).ok().map(|n| n.to_string())
        } else {
            let texto = valor.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
            texto.map(sin_barras)
        };
        if let Some(valor) = valor {
            valores.insert(clave.to_owned(), valor);
        }
    }
    sesiones
}

/// Quita la barra invertida que protege al carácter siguiente.
fn sin_barras(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    let mut caracteres = texto.chars();
    while let Some(c) = caracteres.next() {
        salida.push(if c == '\\' {
            caracteres.next().unwrap_or(c)
        } else {
            c
        });
    }
    salida
}

fn leer_putty(origen: String, mut sesiones: Vec<(String, Valores)>) -> Lectura {
    let mut lectura = Lectura::nueva(origen);
    sesiones.sort_by_key(|(nombre, _)| nombre.to_lowercase());
    for (codificado, valores) in sesiones {
        let nombre = nombre_limpio(&nombre_de_putty(&codificado));
        let texto = |clave: &str| valores.get(clave).map_or("", |v| v.trim());
        let numero = |clave: &str| texto(clave).parse::<u32>().unwrap_or(0);
        let maquina = texto("HostName");
        let usuario = texto("UserName");
        let puerto = u16::try_from(numero("PortNumber")).unwrap_or(0);
        match texto("Protocol") {
            // Los valores por defecto de PuTTY son una sesión más, sin servidor.
            "ssh" | "telnet" | "raw" | "rlogin" if maquina.is_empty() => {}
            "ssh" => {
                let mut notas = Vec::new();
                let mut servidor = Servidor {
                    nombre,
                    destino: con_usuario(usuario, maquina),
                    puerto,
                    llave: texto("PublicKeyFile").to_owned(),
                    comprimir: numero("Compression") != 0,
                    mantener_viva: numero("PingInterval") != 0 || numero("PingIntervalSecs") != 0,
                    ..Servidor::default()
                };
                /// Método de proxy de PuTTY: entrar por otro servidor SSH.
                const POR_SSH: u32 = 6;
                match numero("ProxyMethod") {
                    0 => {}
                    POR_SSH => {
                        let puerto = u16::try_from(numero("ProxyPort")).unwrap_or(0);
                        servidor.salto = salto(texto("ProxyUsername"), texto("ProxyHost"), puerto);
                    }
                    _ => notas.push("Usaba un proxy: no se trae."),
                }
                let (tuneles, faltan) = tuneles_de_putty(texto("PortForwardings"));
                servidor.tuneles = tuneles;
                if faltan {
                    notas.push("Algún túnel no se trae: era de una dirección concreta.");
                }
                if !texto("RemoteCommand").is_empty() {
                    notas.push("Ejecutaba un comando al entrar: no se trae.");
                }
                lectura.agregar(Que::Servidor(servidor), notas);
            }
            "telnet" => lectura.agregar(
                Que::Perfil(Perfil {
                    nombre,
                    conexion: Conexion::Telnet,
                    destino: maquina.to_owned(),
                    puerto,
                    usuario: usuario.to_owned(),
                    ..Perfil::default()
                }),
                Vec::new(),
            ),
            "serial" => lectura.agregar(
                Que::Perfil(Perfil {
                    nombre,
                    conexion: Conexion::Serie,
                    destino: texto("SerialLine").to_owned(),
                    velocidad: numero("SerialSpeed"),
                    ..Perfil::default()
                }),
                Vec::new(),
            ),
            _ => lectura.omitidas += 1,
        }
    }
    lectura
}

fn con_usuario(usuario: &str, maquina: &str) -> String {
    if usuario.is_empty() || maquina.contains('@') {
        maquina.to_owned()
    } else {
        format!("{usuario}@{maquina}")
    }
}

fn salto(usuario: &str, maquina: &str, puerto: u16) -> String {
    let destino = con_usuario(usuario, maquina);
    match puerto {
        0 | PUERTO_SSH => destino,
        puerto => format!("{destino}:{puerto}"),
    }
}

/// `L8080=localhost:80,D1080=`, con `\` delante de los signos especiales. `true` si falta alguno.
fn tuneles_de_putty(texto: &str) -> (Vec<Tunel>, bool) {
    let mut partes = vec![String::new()];
    let mut caracteres = texto.chars();
    while let Some(c) = caracteres.next() {
        match c {
            ',' => partes.push(String::new()),
            c => {
                let c = if c == '\\' {
                    caracteres.next().unwrap_or(c)
                } else {
                    c
                };
                if let Some(parte) = partes.last_mut() {
                    parte.push(c);
                }
            }
        }
    }
    let (mut tuneles, mut faltan) = (Vec::new(), false);
    for parte in partes.iter().filter(|p| !p.trim().is_empty()) {
        // Delante puede ir la familia de direcciones: `4L8080`.
        let parte = parte.trim().trim_start_matches(['4', '6', 'A']);
        let (clave, destino) = parte.split_once('=').unwrap_or((parte, ""));
        let mut letras = clave.chars();
        let tipo = match letras.next() {
            Some('L') => TipoDeTunel::Local,
            Some('R') => TipoDeTunel::Remoto,
            _ => TipoDeTunel::Socks,
        };
        let destino = if tipo == TipoDeTunel::Socks {
            ""
        } else {
            destino
        };
        let tunel = Tunel {
            tipo,
            puerto: letras.as_str().parse().unwrap_or(0),
            destino: destino.to_owned(),
        };
        if tunel.es_valido() {
            tuneles.push(tunel);
        } else {
            faltan = true;
        }
    }
    (tuneles, faltan)
}

/// Valores que se piden de cada sesión.
#[cfg(windows)]
const VALORES: [&str; 16] = [
    "HostName",
    "UserName",
    "PortNumber",
    "Protocol",
    "PublicKeyFile",
    "Compression",
    "PingInterval",
    "PingIntervalSecs",
    "PortForwardings",
    "RemoteCommand",
    "ProxyMethod",
    "ProxyHost",
    "ProxyPort",
    "ProxyUsername",
    "SerialLine",
    "SerialSpeed",
];

#[cfg(windows)]
fn putty_instalado() -> Vec<(String, Valores)> {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegOpenKeyExW(
            raiz: *mut c_void,
            ruta: *const u16,
            opciones: u32,
            acceso: u32,
            clave: *mut *mut c_void,
        ) -> i32;
        fn RegEnumKeyExW(
            clave: *mut c_void,
            indice: u32,
            nombre: *mut u16,
            largo: *mut u32,
            reservado: *mut u32,
            clase: *mut u16,
            largo_clase: *mut u32,
            escrita: *mut u64,
        ) -> i32;
        fn RegGetValueW(
            clave: *mut c_void,
            ruta: *const u16,
            valor: *const u16,
            admitidos: u32,
            tipo: *mut u32,
            datos: *mut c_void,
            largo: *mut u32,
        ) -> i32;
        fn RegCloseKey(clave: *mut c_void) -> i32;
    }

    const USUARIO_ACTUAL: *mut c_void =
        std::ptr::without_provenance_mut(0x8000_0001_u32 as i32 as usize);
    const LEER: u32 = 0x0002_0019;
    const TEXTO: u32 = 0x2;
    const NUMERO: u32 = 0x10;
    const ES_NUMERO: u32 = 4;
    let con_cero = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();

    let ruta = con_cero("Software\\SimonTatham\\PuTTY\\Sessions");
    let mut clave = null_mut();
    // SAFETY: la ruta termina en cero y `clave` recibe un identificador que se cierra al final.
    if unsafe { RegOpenKeyExW(USUARIO_ACTUAL, ruta.as_ptr(), 0, LEER, &raw mut clave) } != 0 {
        return Vec::new();
    }
    let mut sesiones = Vec::new();
    for indice in 0.. {
        let mut nombre = [0_u16; 256];
        let mut largo = nombre.len() as u32;
        // SAFETY: `nombre` tiene sitio para `largo` unidades; lo que no interesa va nulo.
        let resultado = unsafe {
            RegEnumKeyExW(
                clave,
                indice,
                nombre.as_mut_ptr(),
                &raw mut largo,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if resultado != 0 {
            break;
        }
        let mut valores = Valores::new();
        for valor in VALORES {
            let nombre_valor = con_cero(valor);
            let mut datos = vec![0_u16; 4096];
            let mut bytes = (datos.len() * 2) as u32;
            let mut tipo = 0;
            // SAFETY: `nombre` y `nombre_valor` terminan en cero, y `datos` tiene `bytes` bytes.
            let resultado = unsafe {
                RegGetValueW(
                    clave,
                    nombre.as_ptr(),
                    nombre_valor.as_ptr(),
                    TEXTO | NUMERO,
                    &raw mut tipo,
                    datos.as_mut_ptr().cast(),
                    &raw mut bytes,
                )
            };
            if resultado != 0 {
                continue;
            }
            let texto = if tipo == ES_NUMERO {
                (u32::from(datos[0]) | u32::from(datos[1]) << 16).to_string()
            } else {
                let fin = datos.iter().position(|u| *u == 0).unwrap_or(0);
                String::from_utf16_lossy(&datos[..fin])
            };
            valores.insert(valor.to_owned(), texto);
        }
        let nombre = String::from_utf16_lossy(&nombre[..largo as usize]);
        sesiones.push((nombre, valores));
    }
    // SAFETY: se abrió arriba y no se usa después.
    unsafe {
        RegCloseKey(clave);
    }
    sesiones
}

/// En los demás sistemas, un archivo por sesión con líneas `HostName=10.0.0.5`.
#[cfg(not(windows))]
fn putty_instalado() -> Vec<(String, Valores)> {
    let Some(carpeta) = dirs::home_dir().map(|c| c.join(".putty").join("sessions")) else {
        return Vec::new();
    };
    let Ok(archivos) = std::fs::read_dir(carpeta) else {
        return Vec::new();
    };
    let leer = |archivo: std::fs::DirEntry| {
        let texto = en_texto(&std::fs::read(archivo.path()).ok()?);
        let valores = texto.lines().filter_map(|l| l.split_once('='));
        let valores = valores.map(|(c, v)| (c.to_owned(), v.to_owned())).collect();
        Some((archivo.file_name().to_string_lossy().into_owned(), valores))
    };
    archivos.flatten().filter_map(leer).collect()
}

// --- MobaXterm ---

fn sin_escapes(texto: &str) -> String {
    [
        ("__PTVIRG__", ";"),
        ("__DIEZE__", "#"),
        ("__DBLQUO__", "\""),
        ("__PIPE__", "|"),
        ("__PERCENT__", "%"),
    ]
    .iter()
    .fold(texto.to_owned(), |t, (escape, c)| t.replace(escape, c))
}

/// `Nombre=#109#0%servidor%22%usuario%…#fuente%…`, dentro de `[Bookmarks]` y `[Bookmarks_1]`…
fn leer_mobaxterm(origen: String, texto: &str) -> Lectura {
    let mut lectura = Lectura::nueva(origen);
    let mut dentro = false;
    let mut carpeta = String::new();
    for linea in texto.lines().map(str::trim) {
        if let Some(seccion) = linea.strip_prefix('[') {
            dentro = seccion.starts_with("Bookmarks");
            carpeta.clear();
            continue;
        }
        if !dentro {
            continue;
        }
        if let Some(ruta) = linea.strip_prefix("SubRep=") {
            let partes: Vec<String> = ruta
                .split('\\')
                .map(|p| nombre_limpio(&sin_escapes(p)))
                .filter(|p| !p.is_empty())
                .collect();
            carpeta = partes.join(" / ");
            continue;
        }
        let mut grupos = linea.split('#');
        let Some((nombre, _)) = grupos.next().and_then(|g| g.rsplit_once('=')) else {
            continue;
        };
        let (Some(_icono), Some(datos)) = (grupos.next(), grupos.next()) else {
            continue;
        };
        let nombre = nombre_limpio(&sin_escapes(nombre));
        let campos: Vec<&str> = datos.split('%').collect();
        sesion_de_mobaxterm(&mut lectura, nombre, &carpeta, &campos);
    }
    lectura
}

fn sesion_de_mobaxterm(lectura: &mut Lectura, nombre: String, carpeta: &str, campos: &[&str]) {
    let campo = |i: usize| sin_escapes(campos.get(i).unwrap_or(&"").trim());
    let puerto = campo(2).parse().unwrap_or(0);
    let mut notas = Vec::new();
    // `[nombre]` es una de sus credenciales guardadas, y `<default>`, el usuario de Windows.
    let mut usuario = campo(3);
    if usuario.starts_with(['[', '<']) {
        usuario.clear();
        notas.push("Usaba un usuario guardado en MobaXterm: escríbelo al editarla.");
    }
    match campos.first().map(|c| c.trim()) {
        Some("0") => {
            let mut servidor = Servidor {
                nombre,
                destino: con_usuario(&usuario, &campo(1)),
                puerto,
                llave: ruta_de_mobaxterm(&campo(14)),
                grupo: carpeta.to_owned(),
                comprimir: campo(6) == "-1",
                mantener_viva: true,
                ..Servidor::default()
            };
            let maquinas = campo(8);
            if maquinas.contains('|') {
                notas.push("Pasaba por varios servidores: solo se trae la conexión final.");
            } else if !maquinas.is_empty() {
                servidor.salto = salto(&campo(10), &maquinas, campo(9).parse().unwrap_or(0));
            }
            if !campo(7).is_empty() {
                notas.push("Ejecutaba un comando al entrar: no se trae.");
            }
            if !matches!(campo(19).as_str(), "" | "0") {
                notas.push("Usaba un proxy: no se trae.");
            }
            lectura.agregar(Que::Servidor(servidor), notas);
        }
        Some("1") => {
            if !carpeta.is_empty() {
                notas.push("En Krust, telnet no lleva grupo: su carpeta no se trae.");
            }
            let perfil = Perfil {
                nombre,
                conexion: Conexion::Telnet,
                destino: campo(1),
                puerto,
                usuario,
                ..Perfil::default()
            };
            lectura.agregar(Que::Perfil(perfil), notas);
        }
        _ => lectura.omitidas += 1,
    }
}

fn ruta_de_mobaxterm(ruta: &str) -> String {
    let casa = dirs::home_dir()
        .map(|c| c.to_string_lossy().into_owned())
        .unwrap_or_default();
    ruta.replace("_CurrentDrive_:", "C:")
        .replace("_CurrentDrive_", "C:")
        .replace("_ProfileDir_", &casa)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn servidor(e: &Encontrada) -> &Servidor {
        match &e.que {
            Que::Servidor(s) => s,
            Que::Perfil(p) => panic!("no es SSH: {p:?}"),
        }
    }

    fn perfil(e: &Encontrada) -> &Perfil {
        match &e.que {
            Que::Perfil(p) => p,
            Que::Servidor(s) => panic!("es SSH: {s:?}"),
        }
    }

    #[test]
    fn lee_las_sesiones_de_mobaxterm_y_nunca_sus_contrasenas() {
        let texto = "[Bookmarks]\r\nSubRep=\r\nImgNum=42\r\n\
            Router= #98#1%10.0.0.1%2323%%%2%%%%%0%0%%1080%%%0%-1%0#MobaFont%10#0# #-1\r\n\
            Escritorio=#91#4%10.0.0.9%3389%ana\r\n\
            Vacía=#91#1%%23%\r\n\
            [Bookmarks_1]\r\nSubRep=Clientes\\Lima\r\nImgNum=41\r\n\
            Web __DIEZE__1=#109#0%10.0.0.5%22%ana%%-1%-1%htop%puente.ejemplo%2222%luis%0%0%0%_CurrentDrive_:\\no-existe\\id.ppk%%-1#MobaFont%10#0# #-1\r\n\
            Base=; logout#109#0%db.ejemplo%2200%[clave1]%%-1%0%%a__PIPE__b%22__PIPE__22%x__PIPE__y%0#M#0# #-1\r\n\
            Opción=#109#0%-oProxyCommand=calc%22%%#M#0# #-1\r\n\
            [Passwords]\r\nssh22:ana@10.0.0.5=secreto\r\nmobauser@x=#109#0%otro%22%z\r\n";
        let l = leer_mobaxterm("MobaXterm".into(), texto);
        assert_eq!(l.encontradas.len(), 3, "{l:?}");
        // El escritorio remoto, la que no tiene servidor y la que sería una opción de ssh.
        assert_eq!(l.omitidas, 3);

        let router = perfil(&l.encontradas[0]);
        assert_eq!(
            (router.nombre.as_str(), router.destino.as_str()),
            ("Router", "10.0.0.1")
        );
        assert_eq!((router.conexion, router.puerto), (Conexion::Telnet, 2323));

        let web = servidor(&l.encontradas[1]);
        assert_eq!(
            (web.nombre.as_str(), web.destino.as_str()),
            ("Web #1", "ana@10.0.0.5")
        );
        assert_eq!((web.puerto, web.grupo.as_str()), (0, "Clientes / Lima"));
        assert_eq!(web.salto, "luis@puente.ejemplo:2222");
        assert!(web.comprimir && web.llave.is_empty() && web.comando.is_empty());
        assert_eq!(l.encontradas[1].notas.len(), 2);

        let base = servidor(&l.encontradas[2]);
        assert_eq!((base.destino.as_str(), base.puerto), ("db.ejemplo", 2200));
        assert!(base.salto.is_empty());
        assert!(!format!("{l:?}").contains("secreto"));
    }

    #[test]
    fn lee_las_sesiones_de_putty_exportadas() {
        let texto = "Windows Registry Editor Version 5.00\r\n\r\n\
            [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Default%20Settings]\r\n\
            \"HostName\"=\"\"\r\n\"Protocol\"=\"ssh\"\r\n\r\n\
            [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Mi%20%F1and%FA]\r\n\
            \"HostName\"=\"10.0.0.5\"\r\n\"UserName\"=\"ana\"\r\n\"Protocol\"=\"ssh\"\r\n\
            \"PortNumber\"=dword:000008ae\r\n\"PingIntervalSecs\"=dword:0000001e\r\n\
            \"PublicKeyFile\"=\"C:\\\\llaves\\\\ana.ppk\"\r\n\"ProxyMethod\"=dword:00000006\r\n\
            \"ProxyHost\"=\"puente\"\r\n\"ProxyPort\"=dword:00000016\r\n\
            \"PortForwardings\"=\"L8080=localhost:80,4D1080=,R9000=db:5432,L127.0.0.1:81=x:1\"\r\n\r\n\
            [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Consola]\r\n\
            \"Protocol\"=\"serial\"\r\n\"SerialLine\"=\"COM3\"\r\n\"SerialSpeed\"=dword:0001c200\r\n\r\n\
            [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\SshHostKeys]\r\n\"HostName\"=\"no\"\r\n";
        let mut utf16 = vec![0xff, 0xfe];
        utf16.extend(texto.encode_utf16().flat_map(u16::to_le_bytes));
        let sesiones = de_registro(&en_texto(&utf16));
        let l = leer_putty("PuTTY".into(), sesiones);
        assert_eq!((l.encontradas.len(), l.omitidas), (2, 0), "{l:?}");

        let consola = perfil(&l.encontradas[0]);
        assert_eq!(
            (consola.conexion, consola.velocidad),
            (Conexion::Serie, 115_200)
        );
        assert_eq!(consola.destino, "COM3");

        let ssh = servidor(&l.encontradas[1]);
        assert_eq!(
            (ssh.nombre.as_str(), ssh.destino.as_str()),
            ("Mi ñandú", "ana@10.0.0.5")
        );
        assert_eq!((ssh.puerto, ssh.salto.as_str()), (2222, "puente"));
        assert!(ssh.mantener_viva && ssh.llave.is_empty());
        let tuneles: Vec<_> = ssh.tuneles.iter().map(|t| (t.tipo, t.puerto)).collect();
        use TipoDeTunel::{Local, Remoto, Socks};
        assert_eq!(tuneles, [(Local, 8080), (Socks, 1080), (Remoto, 9000)]);
        assert_eq!(l.encontradas[1].notas.len(), 2);
    }

    #[test]
    fn lo_importado_no_repite_nombres_y_se_guarda_bien() {
        let mut c = Configuracion::default();
        let uno = Que::Servidor(Servidor {
            nombre: "Web".into(),
            destino: "ana@web".into(),
            ..Servidor::default()
        });
        let telnet = Que::Perfil(Perfil {
            nombre: "web".into(),
            conexion: Conexion::Telnet,
            destino: "10.0.0.1".into(),
            ..Perfil::default()
        });
        assert!(!uno.ya_esta(&c) && !telnet.ya_esta(&c));
        assert_eq!(
            agregar(&mut c, vec![uno.clone(), telnet.clone(), uno.clone()]),
            3
        );
        assert!(uno.ya_esta(&c) && telnet.ya_esta(&c));
        let nombres: Vec<_> = c.servidores.iter().map(|s| s.nombre.as_str()).collect();
        assert_eq!(nombres, ["Web", "Web (3)"]);
        assert_eq!(c.perfiles[0].nombre, "web (2)");
        let texto = toml::to_string(&c).unwrap();
        assert_eq!(
            Configuracion::desde_texto(&texto).unwrap().servidores,
            c.servidores
        );
    }
}
