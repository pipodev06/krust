//! Visor de archivos: un panel de solo lectura para texto e imágenes, junto a la terminal.

use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use eframe::egui::{self, ColorImage, Rect, Vec2, vec2};
use egui_phosphor::regular as iconos;

use super::botones::{self, Boton};
use super::consulta::Consulta;
use super::enlaces::{self, Destino, Editor};
use super::lateral::{self, Salida};
use super::tema::{self, Paleta};
use super::vista_terminal::indexado;
use crate::configuracion::remoto::{self, Archivo, Avance, CarpetaTemporal, Fallo, SiExiste};
use colores::{Clase, Estado, Idioma, Trozos};
use edicion::{Duda, Edicion};
use markdown::Pagina;

mod colores;
mod edicion;
mod markdown;

const MAX_TEXTO: u64 = 5 * 1024 * 1024;
const MAX_IMAGEN: u64 = 50 * 1024 * 1024;
/// Memoria que puede ocupar una imagen descomprimida: un archivo pequeño puede declarar millones
/// de píxeles.
const MAX_DESCOMPRIMIDA: u64 = 256 * 1024 * 1024;
/// Caracteres que se dibujan de una línea: las de un archivo minificado no caben en una textura.
const MAX_ANCHO: usize = 2_000;
/// Bytes de la línea más larga que lleva colores: se calculan al dibujarla.
const MAX_CON_COLOR: usize = 4_000;
/// Lo que se lee para saber si un archivo es de texto.
const MUESTRA: usize = 8 * 1024;

const IMAGENES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

fn extension(ruta: &Path) -> String {
    ruta.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn es_imagen(ruta: &Path) -> bool {
    IMAGENES.contains(&extension(ruta).as_str())
}

/// El archivo está en este equipo, no es demasiado grande y es una imagen conocida o texto.
pub fn puede_ver(ruta: &Path) -> bool {
    if enlaces::es_de_red(ruta) {
        return false;
    }
    let Ok(datos) = std::fs::metadata(ruta) else {
        return false;
    };
    if !datos.is_file() {
        return false;
    }
    if es_imagen(ruta) {
        return datos.len() <= MAX_IMAGEN;
    }
    datos.len() <= MAX_TEXTO
        && extension(ruta) != "pdf"
        && leer_hasta(ruta, MUESTRA as u64).is_ok_and(|muestra| parece_texto(&muestra))
}

fn parece_texto(muestra: &[u8]) -> bool {
    muestra.starts_with(&[0xff, 0xfe])
        || muestra.starts_with(&[0xfe, 0xff])
        || !muestra.contains(&0)
}

fn leer_hasta(ruta: &Path, limite: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(ruta)?
        .take(limite)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Texto en UTF-8 o en UTF-16 con marca; lo que no se pueda leer sale como `�`.
fn decodificar(bytes: Vec<u8>) -> String {
    let utf16 = |a_numero: fn([u8; 2]) -> u16| {
        let unidades: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|par| a_numero(*par))
            .collect();
        String::from_utf16_lossy(&unidades)
    };
    if bytes.starts_with(&[0xff, 0xfe]) {
        return utf16(u16::from_le_bytes);
    }
    if bytes.starts_with(&[0xfe, 0xff]) {
        return utf16(u16::from_be_bytes);
    }
    let texto = String::from_utf8(bytes)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    match texto.strip_prefix('\u{feff}') {
        Some(resto) => resto.to_owned(),
        None => texto,
    }
}

struct Texto {
    texto: String,
    lineas: Vec<Range<usize>>,
    idioma: Option<&'static Idioma>,
    /// Lo que cada línea recibe abierto de la anterior. Vacío sin idioma.
    estados: Vec<Estado>,
    /// Con formato, si es Markdown.
    pagina: Option<Pagina>,
}

/// Parte de una línea que se dibuja en una fila.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Fila {
    linea: usize,
    /// Contando desde el inicio de la línea.
    inicio: usize,
    fin: usize,
}

impl Texto {
    fn nuevo(texto: String) -> Self {
        let mut lineas = Vec::new();
        let mut inicio = 0;
        for linea in texto.split_inclusive('\n') {
            let util = linea.trim_end_matches(['\n', '\r']).len();
            lineas.push(inicio..inicio + util);
            inicio += linea.len();
        }
        Self {
            texto,
            lineas,
            idioma: None,
            estados: Vec::new(),
            pagina: None,
        }
    }

    /// Prepara los colores y el formato que le tocan por su nombre.
    fn de_archivo(texto: String, ruta: &Path) -> Self {
        let mut leido = Self::nuevo(texto);
        if es_markdown(ruta) && leido.texto.len() <= markdown::MAXIMO {
            leido.pagina = Some(Pagina::leer(&leido.texto));
        }
        let nombre = match extension(ruta) {
            vacia if vacia.is_empty() => ruta
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default(),
            extension => extension,
        };
        leido.idioma = colores::idioma_de(nombre.trim_start_matches('.'));
        if let Some(idioma) = leido.idioma {
            let mut estado = Estado::Nada;
            for rango in &leido.lineas {
                leido.estados.push(estado);
                if rango.len() <= MAX_CON_COLOR {
                    estado = colores::colorear(idioma, &leido.texto[rango.clone()], estado).1;
                }
            }
        }
        leido
    }

    fn entera(&self, indice: usize) -> &str {
        &self.texto[self.lineas[indice].clone()]
    }

    /// Lo que se dibuja de una línea que no se ajusta, contando desde cero.
    fn linea(&self, indice: usize) -> &str {
        let linea = self.entera(indice);
        match linea.char_indices().nth(MAX_ANCHO) {
            Some((corte, _)) => &linea[..corte],
            None => linea,
        }
    }

    fn trozos(&self, indice: usize) -> Trozos {
        match self.idioma {
            Some(idioma) if self.lineas[indice].len() <= MAX_CON_COLOR => {
                colores::colorear(idioma, self.entera(indice), self.estados[indice]).0
            }
            _ => Trozos::new(),
        }
    }

    /// Las líneas partidas para que quepan en `columnas`, por los espacios si se puede.
    fn repartir(&self, columnas: usize) -> Vec<Fila> {
        let mut filas = Vec::with_capacity(self.lineas.len());
        for indice in 0..self.lineas.len() {
            let linea = self.entera(indice);
            let (mut inicio, mut usadas) = (0, 0);
            // Dónde termina el último espacio de la fila.
            let mut espacio = None;
            let mut poner = |inicio, fin| {
                filas.push(Fila {
                    linea: indice,
                    inicio,
                    fin,
                });
            };
            for (lugar, c) in linea.char_indices() {
                let ancho = celdas(c);
                if usadas + ancho > columnas && lugar > inicio {
                    let corte = espacio.unwrap_or(lugar);
                    poner(inicio, corte);
                    inicio = corte;
                    usadas = linea[inicio..lugar].chars().map(celdas).sum();
                    espacio = None;
                }
                usadas += ancho;
                if c == ' ' || c == '\t' {
                    espacio = Some(lugar + c.len_utf8());
                }
            }
            poner(inicio, linea.len());
        }
        filas
    }

    /// Dónde está el texto buscado, sin distinguir mayúsculas ni tildes, como línea y rango en ella.
    fn buscar(&self, buscado: &str) -> Vec<(usize, Range<usize>)> {
        const MAXIMO: usize = 10_000;
        let buscado: Vec<char> = buscado.chars().map(simple).collect();
        let mut encontrados = Vec::new();
        let Some(&primero) = buscado.first() else {
            return encontrados;
        };
        for indice in 0..self.lineas.len() {
            let linea = self.entera(indice);
            let mut desde = 0;
            for (lugar, c) in linea.char_indices() {
                if lugar < desde || simple(c) != primero {
                    continue;
                }
                let mut resto = linea[lugar..].char_indices();
                let igual = buscado
                    .iter()
                    .all(|b| resto.next().is_some_and(|(_, c)| simple(c) == *b));
                if igual {
                    desde = lugar + resto.offset();
                    encontrados.push((indice, lugar..desde));
                    if encontrados.len() >= MAXIMO {
                        return encontrados;
                    }
                }
            }
        }
        encontrados
    }
}

/// Celdas que ocupa un carácter en una fuente de ancho fijo.
fn celdas(c: char) -> usize {
    match c {
        '\t' => 4,
        c => unicode_width::UnicodeWidthChar::width(c).unwrap_or(0),
    }
}

/// En minúscula y sin tilde.
fn simple(c: char) -> char {
    match c.to_lowercase().next().unwrap_or(c) {
        'á' => 'a',
        'é' => 'e',
        'í' => 'i',
        'ó' => 'o',
        'ú' | 'ü' => 'u',
        otro => otro,
    }
}

fn es_markdown(ruta: &Path) -> bool {
    ["md", "markdown", "mdown"].contains(&extension(ruta).as_str())
}

/// Lo que se lee del disco, fuera del hilo de la interfaz.
enum Leido {
    Texto(Texto),
    Imagen {
        imagen: ColorImage,
        /// Tamaño del archivo, que puede ser mayor que el de la textura.
        medidas: (u32, u32),
    },
}

fn leer(ruta: &Path, lado_maximo: u32) -> Result<Leido, String> {
    // Pudo cambiar desde que se pulsó: se vuelve a comprobar antes de abrirlo.
    if enlaces::es_de_red(ruta) {
        return Err("Por seguridad no se abren rutas de red.".to_owned());
    }
    let imagen = es_imagen(ruta);
    let limite = if imagen { MAX_IMAGEN } else { MAX_TEXTO };
    let bytes = leer_hasta(ruta, limite + 1).map_err(|e| format!("No se pudo leer: {e}"))?;
    if bytes.len() as u64 > limite {
        return Err(format!(
            "Pesa más de {} MB. Ábrelo con otro programa.",
            limite / 1024 / 1024
        ));
    }
    if imagen {
        leer_imagen(&bytes, lado_maximo).map_err(|e| format!("No se pudo mostrar la imagen: {e}"))
    } else if parece_texto(&bytes[..bytes.len().min(MUESTRA)]) {
        Ok(Leido::Texto(Texto::de_archivo(decodificar(bytes), ruta)))
    } else {
        Err("No es un archivo de texto.".to_owned())
    }
}

fn leer_imagen(bytes: &[u8], lado_maximo: u32) -> image::ImageResult<Leido> {
    use image::ImageDecoder;
    let mut limites = image::Limits::default();
    limites.max_alloc = Some(MAX_DESCOMPRIMIDA);
    let mut lector = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    lector.limits(limites);
    let mut decodificador = lector.into_decoder()?;
    // Las fotos de un teléfono se guardan giradas y lo indican aparte.
    let giro = decodificador.orientation()?;
    // `limits` solo vale para lo que el decodificador reserva por su cuenta, no para el resultado.
    if decodificador.total_bytes() > MAX_DESCOMPRIMIDA {
        return Err(image::ImageError::Limits(
            image::error::LimitError::from_kind(image::error::LimitErrorKind::InsufficientMemory),
        ));
    }
    let mut imagen = image::DynamicImage::from_decoder(decodificador)?;
    imagen.apply_orientation(giro);
    let medidas = (imagen.width(), imagen.height());
    if medidas.0.max(medidas.1) > lado_maximo {
        imagen = imagen.thumbnail(lado_maximo, lado_maximo);
    }
    let rgba = imagen.into_rgba8();
    let tamano = [rgba.width() as usize, rgba.height() as usize];
    Ok(Leido::Imagen {
        imagen: ColorImage::from_rgba_unmultiplied(tamano, &rgba),
        medidas,
    })
}

enum Contenido {
    Leyendo(Consulta<Result<Leido, String>>),
    Texto {
        texto: Texto,
        /// Línea a la que hay que ir en el próximo cuadro.
        ir_a: Option<usize>,
    },
    Imagen {
        textura: egui::TextureHandle,
        medidas: (u32, u32),
        vista: VistaDeImagen,
    },
    Error(String),
}

/// Cómo se ve la imagen. Sin zoom propio, se ajusta al panel.
#[derive(Default, Clone, Copy)]
struct VistaDeImagen {
    zoom: Option<f32>,
    /// Del centro del panel al centro de la imagen.
    desplazamiento: Vec2,
}

impl VistaDeImagen {
    /// Cambia el zoom sin mover el punto que está a `desde` del centro del panel.
    fn acercar(&mut self, actual: f32, factor: f32, desde: Vec2) {
        let nuevo = (actual * factor).clamp(0.02, 32.0);
        self.desplazamiento = desde - (desde - self.desplazamiento) * (nuevo / actual);
        self.zoom = Some(nuevo);
    }
}

/// Lo que se pidió en el visor.
pub enum Pedido {
    Cerrar,
    /// Lo que se eligió en «Abrir con».
    Abrir(Salida),
    /// Un enlace de una página de Markdown.
    Enlace(Destino),
    /// Sacarlo a su propia pestaña.
    Pestana,
}

/// Lo que el visor necesita saber de donde está.
#[derive(Clone, Copy)]
pub struct Entorno<'a> {
    pub paleta: &'a Paleta,
    pub tamano_fuente: f32,
    /// Con el teclado, las flechas lo recorren y Escape lo cierra.
    pub teclado: bool,
    pub editor_propio: bool,
    /// No comparte la pestaña.
    pub solo: bool,
}

/// La barra para buscar en el archivo.
#[derive(Default)]
struct Buscador {
    abierto: bool,
    enfocar: bool,
    texto: String,
    /// El texto con el que se calcularon `lugares`.
    calculado: String,
    lugares: Vec<(usize, Range<usize>)>,
    actual: usize,
}

/// Filas ya repartidas para un ancho.
struct Reparto {
    columnas: usize,
    filas: Vec<Fila>,
}

/// De dónde sale el archivo.
pub enum Origen {
    Local(PathBuf),
    Remoto(Archivo),
}

/// Un archivo de un servidor. Se ve y se edita una copia temporal, que se sube al guardar.
struct Remoto {
    archivo: Archivo,
    /// La copia. Se conserva mientras se vea.
    _carpeta: Arc<CarpetaTemporal>,
    bajada: Arc<Avance>,
    subida: Option<Consulta<Result<(), Fallo>>>,
    /// La de lo que hay en el servidor, para no pisar lo que otro cambie.
    suma: String,
    /// Lo guardado en la copia aún no está en el servidor.
    pendiente: bool,
    /// Al terminar de subir se deja de editar y, si se indica, se cierra.
    al_terminar: Option<bool>,
}

impl Remoto {
    fn subir(&mut self, ctx: &egui::Context, copia: &Path, aunque_cambiara: bool) {
        self.pendiente = true;
        let (archivo, copia) = (self.archivo.clone(), copia.to_owned());
        let carpeta = Arc::clone(&self._carpeta);
        let si_existe = if aunque_cambiara {
            SiExiste::Reemplazar
        } else {
            SiExiste::SiSigueIgual(self.suma.clone())
        };
        self.subida = Some(Consulta::nueva(ctx, move || {
            let _carpeta = carpeta;
            Some(archivo.subir(&copia, &si_existe, &Avance::default()))
        }));
    }
}

impl Drop for Remoto {
    fn drop(&mut self) {
        self.bajada.cancelado.store(true, Ordering::Relaxed);
    }
}

pub struct Visor {
    /// En este equipo: el archivo, o su copia si es de un servidor.
    ruta: PathBuf,
    remoto: Option<Remoto>,
    linea: Option<u32>,
    /// Panel desde el que se abrió: recibe el foco al cerrar.
    pub origen: Option<usize>,
    contenido: Contenido,
    editores: Consulta<Vec<Editor>>,
    tenia_foco: bool,
    ajustar_lineas: bool,
    /// Markdown con formato, y no su texto original.
    con_formato: bool,
    buscador: Buscador,
    reparto: Option<Reparto>,
    edicion: Option<Edicion>,
    /// Por qué no se puede editar, si se intentó.
    sin_editar: Option<String>,
}

impl Visor {
    pub fn nuevo(
        ctx: &egui::Context,
        archivo: Origen,
        linea: Option<u32>,
        origen: Option<usize>,
    ) -> Self {
        let (ruta, remoto, contenido) = match archivo {
            Origen::Local(ruta) => {
                let contenido = Self::pedir(ctx, &ruta);
                (ruta, None, contenido)
            }
            Origen::Remoto(archivo) => Self::bajar(ctx, archivo),
        };
        Self {
            contenido,
            remoto,
            // El código se lee mejor sin partir.
            ajustar_lineas: matches!(extension(&ruta).as_str(), "" | "txt" | "log" | "csv")
                || es_markdown(&ruta),
            // Para ir a una línea hace falta el original.
            con_formato: linea.is_none(),
            buscador: Buscador::default(),
            reparto: None,
            edicion: None,
            sin_editar: None,
            editores: Consulta::nueva(ctx, || Some(enlaces::editores_instalados())),
            ruta,
            linea,
            origen,
            tenia_foco: false,
        }
    }

    fn pedir(ctx: &egui::Context, ruta: &Path) -> Contenido {
        let ruta = ruta.to_owned();
        let lado = ctx.input(|i| i.max_texture_side) as u32;
        Contenido::Leyendo(Consulta::nueva(ctx, move || Some(leer(&ruta, lado))))
    }

    /// Baja el archivo a una copia nueva y la lee.
    fn bajar(ctx: &egui::Context, archivo: Archivo) -> (PathBuf, Option<Remoto>, Contenido) {
        let nombre = remoto::nombre_local(archivo.nombre());
        let carpeta = match CarpetaTemporal::nueva() {
            Ok(carpeta) => Arc::new(carpeta),
            Err(error) => {
                let error = format!("No se pudo crear la copia temporal: {error}");
                return (nombre.into(), None, Contenido::Error(error));
            }
        };
        let ruta = carpeta.ruta().join(nombre);
        let bajada = Arc::<Avance>::default();
        let lado = ctx.input(|i| i.max_texture_side) as u32;
        let maximo = if es_imagen(&ruta) {
            MAX_IMAGEN
        } else {
            MAX_TEXTO
        };
        let (copia, suya, avance) = (ruta.clone(), Arc::clone(&carpeta), Arc::clone(&bajada));
        let pedido = archivo.clone();
        let consulta = Consulta::nueva(ctx, move || {
            let _carpeta = suya;
            let bajado = pedido.bajar(&copia, Some(maximo), &avance);
            Some(bajado.and_then(|()| leer(&copia, lado)))
        });
        let remoto = Remoto {
            archivo,
            _carpeta: carpeta,
            bajada,
            subida: None,
            suma: String::new(),
            pendiente: false,
            al_terminar: None,
        };
        (ruta, Some(remoto), Contenido::Leyendo(consulta))
    }

    /// Vuelve a leerlo de donde salió.
    fn recargar(&mut self, ctx: &egui::Context) {
        if let Some(remoto) = &self.remoto {
            let archivo = remoto.archivo.clone();
            (self.ruta, self.remoto, self.contenido) = Self::bajar(ctx, archivo);
        } else {
            self.contenido = Self::pedir(ctx, &self.ruta);
        }
    }

    /// Muestra ese archivo.
    pub fn es(&self, archivo: &Origen) -> bool {
        match (archivo, &self.remoto) {
            (Origen::Local(ruta), None) => *ruta == self.ruta,
            (Origen::Remoto(archivo), Some(remoto)) => *archivo == remoto.archivo,
            _ => false,
        }
    }

    /// Lo distingue de los demás aunque se vuelva a bajar.
    fn clave(&self) -> egui::IdSalt {
        match &self.remoto {
            Some(remoto) => egui::IdSalt::new(&remoto.archivo),
            None => egui::IdSalt::new(&self.ruta),
        }
    }

    pub fn nombre(&self) -> String {
        if let Some(remoto) = &self.remoto {
            return remoto.archivo.nombre().to_owned();
        }
        self.ruta
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Abre la barra de búsqueda, o vuelve a ella.
    pub fn buscar(&mut self) {
        if self.edicion.is_none() && matches!(self.contenido, Contenido::Texto { .. }) {
            self.buscador.abierto = true;
            self.buscador.enfocar = true;
            self.con_formato = false;
        }
    }

    /// Hay cambios que se perderían al cerrarlo.
    pub fn sin_guardar(&self) -> bool {
        self.edicion.as_ref().is_some_and(Edicion::hay_cambios)
            || self.remoto.as_ref().is_some_and(|r| r.pendiente)
    }

    #[cfg(test)]
    pub fn escribir_en_pruebas(&mut self, texto: &str) {
        let mut edicion = Edicion::nueva(&self.ruta, None).unwrap();
        edicion.escribir_en_pruebas(texto);
        self.edicion = Some(edicion);
    }

    fn editar(&mut self) {
        let Contenido::Texto { texto, .. } = &self.contenido else {
            return;
        };
        self.sin_editar = None;
        match Edicion::nueva(&self.ruta, texto.idioma) {
            Ok(edicion) => {
                if let Some(remoto) = &mut self.remoto {
                    remoto.suma = edicion.suma();
                }
                self.edicion = Some(edicion);
                self.buscador.abierto = false;
            }
            Err(motivo) => self.sin_editar = Some(motivo),
        }
    }

    /// Vuelve a solo ver, con lo que haya en el disco.
    fn dejar_de_editar(&mut self, ctx: &egui::Context) {
        self.edicion = None;
        self.tenia_foco = false;
        self.recargar(ctx);
    }

    /// Recoge lo que se subió. Devuelve si toca dejar de editar y, entonces, si también cerrar.
    fn revisar_subida(&mut self) -> Option<bool> {
        let (remoto, edicion) = (self.remoto.as_mut()?, self.edicion.as_mut()?);
        let resultado = remoto.subida.as_mut()?.tomar()?;
        remoto.subida = None;
        let al_terminar = remoto.al_terminar.take();
        let interrumpida = || Err(Fallo::Otro("se interrumpió.".to_owned()));
        match resultado.unwrap_or_else(interrumpida) {
            Ok(()) => {
                remoto.pendiente = false;
                remoto.suma = edicion.suma();
                if let Some(cerrar) = al_terminar.filter(|_| edicion.hay_cambios()) {
                    // Se siguió escribiendo mientras subía.
                    edicion.duda = Some(Duda::SinGuardar { cerrar });
                    return None;
                }
                return al_terminar;
            }
            Err(Fallo::Cambio) => edicion.duda = Some(Duda::Cambio),
            Err(fallo) => {
                let texto = format!("No se subió: {}", fallo.texto());
                edicion.duda = Some(Duda::Error(texto));
            }
        }
        None
    }

    /// Carpeta del archivo, si es de este equipo.
    pub fn carpeta(&self) -> Option<String> {
        if self.remoto.is_some() {
            return None;
        }
        self.ruta.parent().map(|c| c.to_string_lossy().into_owned())
    }

    fn recoger(&mut self, ctx: &egui::Context) {
        let Contenido::Leyendo(consulta) = &mut self.contenido else {
            return;
        };
        let Some(leido) = consulta.tomar() else {
            return;
        };
        self.reparto = None;
        self.buscador.calculado.clear();
        self.contenido = match leido {
            Some(Ok(Leido::Texto(texto))) => Contenido::Texto {
                ir_a: self.linea.map(|l| l.saturating_sub(1) as usize),
                texto,
            },
            Some(Ok(Leido::Imagen { imagen, medidas })) => Contenido::Imagen {
                textura: ctx.load_texture("visor", imagen, egui::TextureOptions::LINEAR),
                medidas,
                vista: VistaDeImagen::default(),
            },
            Some(Err(error)) => Contenido::Error(error),
            None => Contenido::Error("No se pudo leer el archivo.".to_owned()),
        };
    }

    /// Dibuja el visor en `rect`.
    pub fn mostrar(&mut self, ui: &mut egui::Ui, rect: Rect, entorno: Entorno) -> Option<Pedido> {
        let Entorno {
            paleta,
            tamano_fuente,
            teclado,
            ..
        } = entorno;
        let ctx = ui.ctx().clone();
        self.recoger(&ctx);
        ui.painter().rect_filled(rect, 0.0, paleta.fondo);
        let alto_de_barra = ui.spacing().interact_size.y + 8.0;
        let (cabecera, mut cuerpo) = rect.split_top_bottom_at_y(rect.min.y + alto_de_barra);
        if self.edicion.is_some() {
            return self.mostrar_edicion(ui, cabecera, cuerpo, entorno);
        }
        let mut pedido = self.cabecera(ui, cabecera, entorno);
        if self.sin_editar.is_some() {
            let (barra, resto) = cuerpo.split_top_bottom_at_y(cuerpo.min.y + alto_de_barra);
            cuerpo = resto;
            let motivo = self.sin_editar.clone().unwrap_or_default();
            let mut barra = franja(ui, barra, paleta);
            if Boton::nuevo(iconos::X, "Cerrar el aviso")
                .angosto(true)
                .mostrar(&mut barra)
                .clicked()
            {
                self.sin_editar = None;
            }
            mensaje(&mut barra, &motivo, paleta.advertencia);
        }
        if teclado {
            let editar =
                |i: &mut egui::InputState| i.consume_key(egui::Modifiers::COMMAND, egui::Key::E);
            if ctx.input_mut(editar) {
                self.editar();
            }
            let (buscar, ajustar) = ctx.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::COMMAND, egui::Key::F),
                    i.consume_key(egui::Modifiers::ALT, egui::Key::Z),
                )
            });
            if buscar {
                self.buscar();
            }
            self.ajustar_lineas ^= ajustar;
        }
        let mut escribiendo = false;
        if self.buscador.abierto {
            let (barra, resto) = cuerpo.split_top_bottom_at_y(cuerpo.min.y + alto_de_barra);
            cuerpo = resto;
            escribiendo = self.barra_de_busqueda(ui, barra, paleta, teclado);
        }

        // Al recibir el foco se lo quita a la terminal; después, Tab recorre los botones.
        let respuesta = ui.interact(
            cuerpo,
            ui.scope_id().with("cuerpo"),
            egui::Sense::click_and_drag(),
        );
        if teclado && !self.tenia_foco && !escribiendo {
            respuesta.request_focus();
        }
        self.tenia_foco = teclado;
        if teclado && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            if self.buscador.abierto {
                self.buscador.abierto = false;
                respuesta.request_focus();
            } else {
                pedido = Some(Pedido::Cerrar);
            }
        }

        let mut dentro = ui.new_child(egui::UiBuilder::new().max_rect(cuerpo.shrink(8.0)));
        dentro.set_clip_rect(cuerpo.intersect(ui.clip_rect()));
        let clave = self.clave();
        match &mut self.contenido {
            Contenido::Leyendo(_) => {
                dentro.weak("Leyendo…");
            }
            Contenido::Error(error) => {
                dentro.label(error.as_str());
            }
            Contenido::Texto { texto, .. } if texto.lineas.is_empty() => {
                dentro.weak("Archivo vacío.");
            }
            Contenido::Texto { texto, ir_a } => {
                let paso = paso_del_teclado(&dentro, tamano_fuente, teclado && !escribiendo);
                if let Some(pagina) = texto.pagina.as_ref().filter(|_| self.con_formato) {
                    let salto = dentro.push_id((clave, "formato"), |ui| {
                        pagina.mostrar(ui, paleta, tamano_fuente, paso.y)
                    });
                    if let Some(enlace) = salto.inner {
                        let carpeta = self.ruta.parent().unwrap_or(Path::new(""));
                        // Los de un archivo remoto llevan a su servidor, no a este equipo.
                        let remoto = self.remoto.is_some();
                        pedido = markdown::destino_de(&enlace, carpeta)
                            .filter(|d| !remoto || matches!(d, Destino::Url(_)))
                            .map(Pedido::Enlace)
                            .or(pedido);
                    }
                    return pedido;
                }
                let hoja = Hoja {
                    texto,
                    marcada: self.linea.map(|l| l.saturating_sub(1) as usize),
                    lugares: if self.buscador.abierto {
                        &self.buscador.lugares
                    } else {
                        &[]
                    },
                    actual: self.buscador.actual,
                    ajustar: self.ajustar_lineas,
                };
                // Cada archivo recuerda su posición; si no, uno nuevo se abriría donde quedó el otro.
                dentro.push_id(clave, |ui| {
                    hoja.mostrar(
                        ui,
                        &mut self.reparto,
                        ir_a.take(),
                        paleta,
                        tamano_fuente,
                        paso,
                    );
                });
            }
            Contenido::Imagen {
                textura,
                medidas,
                vista,
            } => mostrar_imagen(ui, cuerpo, &respuesta, textura, *medidas, vista),
        }
        pedido
    }

    /// El visor mientras se edita: guardar, salir y lo que haya que preguntar.
    fn mostrar_edicion(
        &mut self,
        ui: &mut egui::Ui,
        cabecera: Rect,
        mut cuerpo: Rect,
        entorno: Entorno,
    ) -> Option<Pedido> {
        let Entorno {
            paleta, teclado, ..
        } = entorno;
        let ctx = ui.ctx().clone();
        let nombre = self.nombre();
        let clave = self.clave();
        let mut terminado = self.revisar_subida();
        let edicion = self.edicion.as_mut()?;
        let subiendo = self.remoto.as_ref().is_some_and(|r| r.subida.is_some());
        let pendiente = self.remoto.as_ref().is_some_and(|r| r.pendiente);
        let cambios = edicion.hay_cambios() || pendiente;
        let (mut guardar, mut salir, mut cerrar) = (false, false, false);
        if teclado {
            ctx.input_mut(|i| {
                guardar = i.consume_key(egui::Modifiers::COMMAND, egui::Key::S);
                salir = i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
                self.ajustar_lineas ^= i.consume_key(egui::Modifiers::ALT, egui::Key::Z);
            });
        }
        let mut barra = franja(ui, cabecera, paleta);
        let boton_cerrar = Boton::nuevo(iconos::X, "Cerrar");
        let listo = Boton::nuevo(iconos::EYE, "Dejar de editar").ayuda("Esc");
        let boton_guardar = Boton::nuevo(iconos::FLOPPY_DISK, "Guardar").ayuda("Ctrl+S");
        let con_texto =
            botones::cuantos_con_texto(&barra, &[&boton_guardar, &listo, &boton_cerrar], 110.0);
        cerrar |= boton_cerrar
            .angosto(con_texto < 3)
            .mostrar(&mut barra)
            .clicked();
        salir |= listo.angosto(con_texto < 2).mostrar(&mut barra).clicked();
        guardar |= boton_guardar
            .angosto(con_texto < 1)
            .puede(cambios && !subiendo)
            .mostrar(&mut barra)
            .clicked();
        let titulo = if subiendo {
            format!("{nombre} · subiendo…")
        } else if cambios {
            format!("{nombre} · sin guardar")
        } else {
            nombre
        };
        mensaje(&mut barra, &titulo, paleta.texto);

        // Con Escape, primero se quita la pregunta que hubiera.
        if salir && edicion.duda.take().is_some() {
            salir = false;
            edicion.enfocar = true;
        }
        // Si se guarda aunque el archivo cambiara, y si después se deja de editar o se cierra.
        let mut por_guardar = None;
        if guardar && cambios && !subiendo {
            por_guardar = Some((false, None));
        }
        if salir || cerrar {
            if let Some(remoto) = self.remoto.as_mut().filter(|_| subiendo) {
                remoto.al_terminar = Some(cerrar);
            } else if cambios {
                edicion.duda = Some(Duda::SinGuardar { cerrar });
            } else {
                terminado = Some(cerrar);
            }
        }
        if let Some(duda) = edicion.duda.clone() {
            let alto = cabecera.height();
            let (zona, resto) = cuerpo.split_top_bottom_at_y(cuerpo.min.y + alto);
            cuerpo = resto;
            let mut barra = franja(ui, zona, paleta);
            let ui = &mut barra;
            let pulsado =
                |ui: &mut egui::Ui, icono, texto| Boton::nuevo(icono, texto).mostrar(ui).clicked();
            let texto = match duda {
                Duda::SinGuardar { cerrar } => {
                    if pulsado(ui, iconos::TRASH, "Descartar") {
                        terminado = Some(cerrar);
                    }
                    if pulsado(ui, iconos::FLOPPY_DISK, "Guardar") {
                        por_guardar = Some((false, Some(cerrar)));
                    }
                    "Hay cambios sin guardar.".to_owned()
                }
                Duda::Cambio => {
                    if pulsado(ui, iconos::ARROW_CLOCKWISE, "Descartar lo mío") {
                        terminado = Some(false);
                    }
                    if pulsado(ui, iconos::FLOPPY_DISK, "Guardar igual") {
                        por_guardar = Some((true, None));
                    }
                    if self.remoto.is_some() {
                        "Cambió en el servidor.".to_owned()
                    } else {
                        "Otro programa cambió o borró el archivo.".to_owned()
                    }
                }
                Duda::Error(error) => {
                    if pulsado(ui, iconos::CHECK, "Entendido") {
                        edicion.duda = None;
                    }
                    error
                }
            };
            mensaje(ui, &texto, paleta.advertencia);
        }
        if let Some((aunque_cambiara, al_terminar)) = por_guardar
            && edicion.guardar(&self.ruta, aunque_cambiara)
        {
            if let Some(remoto) = &mut self.remoto {
                remoto.al_terminar = al_terminar;
                remoto.subir(&ctx, &self.ruta, aunque_cambiara);
            } else {
                terminado = al_terminar;
            }
        }
        if let Some(cerrar) = terminado {
            if cerrar {
                self.edicion = None;
                return Some(Pedido::Cerrar);
            }
            self.dejar_de_editar(&ctx);
            return None;
        }
        // Al volver al panel, el teclado es para el texto.
        edicion.enfocar |= teclado && !self.tenia_foco;
        self.tenia_foco = teclado;
        let mut dentro = ui.new_child(egui::UiBuilder::new().max_rect(cuerpo.shrink(8.0)));
        dentro.set_clip_rect(cuerpo.intersect(ui.clip_rect()));
        let ajustar = self.ajustar_lineas;
        dentro.push_id((clave, "edicion"), |ui| {
            edicion.mostrar(ui, paleta, entorno.tamano_fuente, ajustar, teclado);
        });
        None
    }

    /// Devuelve si el campo tiene el teclado.
    fn barra_de_busqueda(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        paleta: &Paleta,
        teclado: bool,
    ) -> bool {
        let Contenido::Texto { texto, ir_a } = &mut self.contenido else {
            return false;
        };
        let b = &mut self.buscador;
        ui.painter().rect_filled(rect, 0.0, paleta.superficie);
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(8.0, 4.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        let ancho = (ui.available_width() - 210.0).clamp(80.0, 320.0);
        let campo = ui.add(
            tema::campo(&mut b.texto)
                .hint_text("Buscar en el archivo")
                .desired_width(ancho),
        );
        if std::mem::take(&mut b.enfocar) {
            campo.request_focus();
        }
        let mut mover = 0;
        if b.texto != b.calculado {
            b.lugares = texto.buscar(&b.texto);
            b.calculado.clone_from(&b.texto);
            b.actual = 0;
            if let Some((linea, _)) = b.lugares.first() {
                *ir_a = Some(*linea);
            }
        }
        // Al pulsar Intro el campo suelta el teclado: se lo devuelve para seguir.
        if campo.lost_focus() && teclado && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            mover = if ui.input(|i| i.modifiers.shift) {
                -1
            } else {
                1
            };
            campo.request_focus();
        }
        let hay = !b.lugares.is_empty();
        let anterior = Boton::nuevo(iconos::CARET_UP, "Anterior").ayuda("Mayús+Intro");
        if anterior.angosto(true).puede(hay).mostrar(&mut ui).clicked() {
            mover = -1;
        }
        let siguiente = Boton::nuevo(iconos::CARET_DOWN, "Siguiente").ayuda("Intro");
        if siguiente
            .angosto(true)
            .puede(hay)
            .mostrar(&mut ui)
            .clicked()
        {
            mover = 1;
        }
        if mover != 0 && hay {
            let total = b.lugares.len() as isize;
            b.actual = (b.actual as isize + mover).rem_euclid(total) as usize;
            *ir_a = Some(b.lugares[b.actual].0);
        }
        if !b.texto.is_empty() {
            ui.weak(if hay {
                format!("{} de {}", b.actual + 1, b.lugares.len())
            } else {
                "Sin resultados".to_owned()
            });
        }
        let cerrar = Boton::nuevo(iconos::X, "Cerrar la búsqueda").ayuda("Esc");
        if cerrar.angosto(true).mostrar(&mut ui).clicked() {
            b.abierto = false;
        }
        campo.has_focus()
    }

    fn cabecera(&mut self, ui: &mut egui::Ui, rect: Rect, entorno: Entorno) -> Option<Pedido> {
        /// Lo que se reserva para el nombre del archivo antes de quitar el texto de los botones.
        const PARA_EL_NOMBRE: f32 = 110.0;
        let mut pedido = None;
        ui.painter()
            .rect_filled(rect, 0.0, entorno.paleta.superficie);
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(8.0, 0.0)))
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let ui = &mut ui;
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing.x = 4.0;
        let cerrar = Boton::nuevo(iconos::X, "Cerrar").ayuda("Esc");
        let abrir = match self.remoto {
            Some(_) => Boton::nuevo(iconos::DOWNLOAD_SIMPLE, "Descargar"),
            None => Boton::nuevo(iconos::ARROW_SQUARE_OUT, "Abrir con"),
        };
        let recargar = Boton::nuevo(iconos::ARROW_CLOCKWISE, "Recargar").ayuda("Leerlo de nuevo");
        let mas = Boton::nuevo(iconos::DOTS_THREE, "Más");
        let copiar = Boton::nuevo(iconos::COPY, "Copiar").ayuda("Copiar todo");
        let buscar = Boton::nuevo(iconos::MAGNIFYING_GLASS, "Buscar").ayuda("Ctrl+F");
        let editar = Boton::nuevo(iconos::PENCIL_SIMPLE, "Editar").ayuda("Ctrl+E");
        let formato = if self.con_formato {
            Boton::nuevo(iconos::CODE, "Ver original")
        } else {
            Boton::nuevo(iconos::TEXT_AA, "Ver con formato")
        };
        let ajustar = Boton::nuevo(iconos::CORNERS_OUT, "Ajustar").ayuda("Que quepa en el panel");
        let real = Boton::nuevo(iconos::MAGNIFYING_GLASS_PLUS, "Tamaño real");
        // Del que más falta hace que se lea al que se reconoce solo.
        let mut orden = match &self.contenido {
            Contenido::Imagen { .. } => vec![&real, &ajustar],
            Contenido::Texto { texto, .. } if texto.pagina.is_some() => {
                vec![&formato, &editar, &buscar, &copiar]
            }
            _ => vec![&editar, &buscar, &copiar],
        };
        orden.extend([&abrir, &recargar, &mas, &cerrar]);
        let con_texto = botones::cuantos_con_texto(ui, &orden, PARA_EL_NOMBRE);
        // Contando desde el último, qué botón ya no lleva texto.
        let total = orden.len();
        let sin_texto = |desde_el_final: usize| total - desde_el_final >= con_texto;
        if cerrar.angosto(sin_texto(1)).mostrar(ui).clicked() {
            pedido = Some(Pedido::Cerrar);
        }
        mas.angosto(sin_texto(2)).menu(ui, |ui| {
            if matches!(self.contenido, Contenido::Texto { .. }) {
                let puede = !self.se_ve_con_formato();
                let casilla = egui::Checkbox::new(&mut self.ajustar_lineas, "Ajustar líneas");
                ui.add_enabled(puede, casilla).on_hover_text("Alt+Z");
            }
            let pestana = egui::Button::new("Pasar a una pestaña");
            if ui.add_enabled(!entorno.solo, pestana).clicked() {
                pedido = Some(Pedido::Pestana);
                ui.close();
            }
        });
        if recargar.angosto(sin_texto(3)).mostrar(ui).clicked() {
            self.recargar(ui.ctx());
        }
        let destino = Destino::Archivo {
            ruta: self.ruta.clone(),
            linea: self.linea,
            columna: None,
        };
        let editores = self.editores.revisar().and_then(Option::as_ref);
        let abrir = abrir.angosto(sin_texto(4));
        if let Some(remoto) = &self.remoto {
            if abrir.mostrar(ui).clicked() {
                pedido = Some(Pedido::Abrir(Salida::Descargar(remoto.archivo.clone())));
            }
        } else {
            abrir.menu(ui, |ui| {
                let propio = entorno.editor_propio;
                if let Some(s) = lateral::menu_abrir_con(ui, editores, propio, &destino) {
                    pedido = Some(Pedido::Abrir(s));
                }
            });
        }
        let mut detalle = None;
        let (mut abrir_busqueda, mut empezar_a_editar) = (false, false);
        match &mut self.contenido {
            Contenido::Imagen { medidas, vista, .. } => {
                if ajustar.angosto(sin_texto(5)).mostrar(ui).clicked() {
                    *vista = VistaDeImagen::default();
                }
                if real.angosto(sin_texto(6)).mostrar(ui).clicked() {
                    *vista = VistaDeImagen {
                        zoom: Some(1.0),
                        ..Default::default()
                    };
                }
                detalle = Some(format!("{} × {}", medidas.0, medidas.1));
            }
            Contenido::Texto { texto, .. } => {
                if copiar.angosto(sin_texto(5)).mostrar(ui).clicked() {
                    ui.ctx().copy_text(texto.texto.clone());
                }
                abrir_busqueda = buscar.angosto(sin_texto(6)).mostrar(ui).clicked();
                empezar_a_editar = editar.angosto(sin_texto(7)).mostrar(ui).clicked();
                if texto.pagina.is_some() && formato.angosto(sin_texto(8)).mostrar(ui).clicked() {
                    self.con_formato = !self.con_formato;
                    self.buscador.abierto = false;
                }
                detalle = Some(match texto.lineas.len() {
                    1 => "1 línea".to_owned(),
                    n => format!("{n} líneas"),
                });
            }
            Contenido::Leyendo(_) | Contenido::Error(_) => {}
        }
        if abrir_busqueda {
            self.buscar();
        }
        if empezar_a_editar {
            self.editar();
        }
        if let Some(detalle) = detalle.filter(|_| ui.available_width() > PARA_EL_NOMBRE + 60.0) {
            ui.weak(detalle);
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let nombre = self.nombre();
            let fuente = egui::TextStyle::Body.resolve(ui.style());
            let color = entorno.paleta.texto;
            let medida = ui
                .painter()
                .layout_no_wrap(nombre.clone(), fuente, color)
                .size()
                .x;
            let cabe_carpeta = ui.available_width() > medida + 90.0;
            let de_servidor =
                |r: &Remoto, ruta: &str| format!("{}:{ruta}", r.archivo.servidor.destino);
            let (completa, carpeta) = match &self.remoto {
                Some(r) => (
                    de_servidor(r, &r.archivo.ruta).into(),
                    Some(de_servidor(r, r.archivo.carpeta())),
                ),
                None => (self.ruta.to_string_lossy(), self.carpeta()),
            };
            ui.add(egui::Label::new(nombre).truncate())
                .on_hover_text(completa.as_ref());
            if let Some(carpeta) = carpeta.filter(|_| cabe_carpeta) {
                ui.add_space(6.0);
                let texto = egui::RichText::new(carpeta).weak();
                ui.add(egui::Label::new(texto).truncate())
                    .on_hover_text(completa.as_ref());
            }
        });
        pedido
    }

    fn se_ve_con_formato(&self) -> bool {
        self.con_formato
            && matches!(&self.contenido, Contenido::Texto { texto, .. } if texto.pagina.is_some())
    }
}

/// Barra de lado a lado, que se llena desde la derecha.
fn franja(ui: &mut egui::Ui, rect: Rect, paleta: &Paleta) -> egui::Ui {
    ui.painter().rect_filled(rect, 0.0, paleta.superficie);
    let mut barra = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("franja", rect.min.y as i32))
            .max_rect(rect.shrink2(vec2(8.0, 0.0)))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    barra.set_clip_rect(rect.intersect(ui.clip_rect()));
    barra.spacing_mut().item_spacing.x = 4.0;
    barra
}

/// Lo que se lee a la izquierda de una barra. Si no cabe, se completa al pasar el mouse.
fn mensaje(barra: &mut egui::Ui, texto: &str, color: egui::Color32) {
    barra.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let texto = egui::RichText::new(texto).color(color);
        ui.add(egui::Label::new(texto).truncate());
    });
}

/// Alto de una línea de texto y ancho de una cifra.
fn medidas_de_fila(ui: &egui::Ui, fuente: &egui::FontId) -> (f32, f32) {
    const INTERLINEADO: f32 = 1.3;
    ui.fonts_mut(|f| {
        let alto = (f.row_height(fuente) * INTERLINEADO).round();
        (alto, f.glyph_width(fuente, '0'))
    })
}

/// Cuánto desplazan las teclas pulsadas.
fn paso_del_teclado(ui: &egui::Ui, tamano: f32, teclado: bool) -> Vec2 {
    if !teclado {
        return Vec2::ZERO;
    }
    let fuente = egui::FontId::monospace(tamano);
    let (alto, cifra) = medidas_de_fila(ui, &fuente);
    let visible = ui.available_height();
    /// Más que cualquier archivo: lleva al principio o al final.
    const TODO: f32 = 1e8;
    ui.input(|i| {
        let pulsada = |tecla| i.num_presses(tecla) as f32;
        let vertical = (pulsada(egui::Key::ArrowUp) - pulsada(egui::Key::ArrowDown)) * alto
            + (pulsada(egui::Key::PageUp) - pulsada(egui::Key::PageDown)) * (visible - alto)
            + (pulsada(egui::Key::Home) - pulsada(egui::Key::End)) * TODO;
        let horizontal = pulsada(egui::Key::ArrowLeft) - pulsada(egui::Key::ArrowRight);
        vec2(horizontal * cifra * 4.0, vertical)
    })
}

/// El texto de un archivo tal como se ve ahora.
struct Hoja<'a> {
    texto: &'a Texto,
    marcada: Option<usize>,
    /// Lo encontrado, en orden.
    lugares: &'a [(usize, Range<usize>)],
    actual: usize,
    ajustar: bool,
}

impl Hoja<'_> {
    fn mostrar(
        &self,
        ui: &mut egui::Ui,
        reparto: &mut Option<Reparto>,
        ir_a: Option<usize>,
        paleta: &Paleta,
        tamano: f32,
        paso: Vec2,
    ) {
        const SEPARACION: f32 = 12.0;
        ui.spacing_mut().item_spacing = vec2(SEPARACION, 0.0);
        let fuente = egui::FontId::monospace(tamano);
        let (alto, cifra) = medidas_de_fila(ui, &fuente);
        // Si no, cada fila mediría lo que un botón y no se llegaría al final del archivo.
        ui.spacing_mut().interact_size.y = 0.0;
        let lineas = self.texto.lineas.len();
        let margen = lineas.to_string().len() as f32 * cifra;
        // La barra de desplazamiento no debe tapar el final de las líneas.
        let ancho = ui.available_width() - margen - SEPARACION - 14.0;
        let filas = if self.ajustar {
            let columnas = ((ancho / cifra) as usize).max(10);
            if reparto.as_ref().is_none_or(|r| r.columnas != columnas) {
                *reparto = Some(Reparto {
                    columnas,
                    filas: self.texto.repartir(columnas),
                });
            }
            reparto.as_ref().map(|r| r.filas.as_slice())
        } else {
            None
        };
        let total = filas.map_or(lineas, <[Fila]>::len);
        let fila_en = |n: usize| match filas {
            Some(filas) => filas[n],
            None => Fila {
                linea: n,
                inicio: 0,
                fin: self.texto.linea(n).len(),
            },
        };
        let mut zona = egui::ScrollArea::both().auto_shrink([false, false]);
        if let Some(linea) = ir_a {
            // Si se busca, a la fila de lo encontrado; si no, al inicio de la línea.
            let buscado = self.lugares.get(self.actual).filter(|(l, _)| *l == linea);
            let lugar = buscado.map_or(0, |(_, rango)| rango.start);
            let destino = match filas {
                Some(filas) => filas
                    .partition_point(|f| (f.linea, f.inicio) <= (linea, lugar))
                    .saturating_sub(1),
                None => linea.min(total),
            };
            let arriba = destino as f32 * alto - ui.available_height() / 3.0;
            zona = zona.vertical_scroll_offset(arriba.max(0.0));
            if filas.is_none() {
                let antes: usize = self.texto.entera(linea.min(lineas - 1))[..lugar]
                    .chars()
                    .map(celdas)
                    .sum();
                let x = (antes as f32 + 10.0) * cifra - ancho;
                zona = zona.horizontal_scroll_offset(x.max(0.0));
            }
        }
        zona.show_rows(ui, alto, total, |ui, visibles| {
            if paso != Vec2::ZERO {
                ui.scroll_with_delta(paso);
            }
            for n in visibles {
                let fila = fila_en(n);
                self.fila(ui, fila, paleta, &fuente, vec2(margen, alto));
            }
        });
    }

    fn fila(
        &self,
        ui: &mut egui::Ui,
        fila: Fila,
        paleta: &Paleta,
        fuente: &egui::FontId,
        numero: Vec2,
    ) {
        ui.horizontal(|ui| {
            ui.set_height(numero.y);
            if self.marcada == Some(fila.linea) {
                let visible = ui.clip_rect().x_range();
                let franja = Rect::from_x_y_ranges(visible, ui.max_rect().y_range());
                ui.painter().rect_filled(franja, 2.0, paleta.primario_suave);
            }
            let (margen, _) = ui.allocate_exact_size(numero, egui::Sense::hover());
            // Lo que sigue de una línea partida va sin número.
            if fila.inicio == 0 {
                ui.painter().text(
                    margen.right_center(),
                    egui::Align2::RIGHT_CENTER,
                    fila.linea + 1,
                    fuente.clone(),
                    paleta.texto_tenue,
                );
            }
            let primero = self.lugares.partition_point(|(l, _)| *l < fila.linea);
            let marcas: Vec<(Range<usize>, bool)> = self.lugares[primero..]
                .iter()
                .enumerate()
                .take_while(|(_, (l, _))| *l == fila.linea)
                .map(|(i, (_, rango))| (rango.clone(), primero + i == self.actual))
                .collect();
            let mut trabajo = egui::text::LayoutJob::default();
            agregar_linea(
                &mut trabajo,
                &self.texto.entera(fila.linea)[fila.inicio..fila.fin],
                fila.inicio,
                &self.texto.trozos(fila.linea),
                &marcas,
                paleta,
                fuente.size,
            );
            ui.add(egui::Label::new(trabajo).selectable(true).extend());
        });
    }
}

fn agregar(
    trabajo: &mut egui::text::LayoutJob,
    texto: &str,
    tamano: f32,
    color: egui::Color32,
    fondo: Option<egui::Color32>,
) {
    let formato = egui::TextFormat {
        font_id: egui::FontId::monospace(tamano),
        color,
        background: fondo.unwrap_or(egui::Color32::TRANSPARENT),
        ..Default::default()
    };
    trabajo.append(texto, 0.0, formato);
}

/// Agrega parte de una línea, que empieza en su byte `inicio`, con sus colores y lo encontrado.
/// `trozos` y `marcas` cuentan desde el inicio de la línea completa.
fn agregar_linea(
    trabajo: &mut egui::text::LayoutJob,
    parte: &str,
    inicio: usize,
    trozos: &[(Range<usize>, Clase)],
    marcas: &[(Range<usize>, bool)],
    paleta: &Paleta,
    tamano: f32,
) {
    let fin = inicio + parte.len();
    // Donde cambia algo.
    let bordes = trozos.iter().map(|(r, _)| r);
    let mut cortes: Vec<usize> = bordes
        .chain(marcas.iter().map(|(r, _)| r))
        .flat_map(|r| [r.start, r.end])
        .filter(|c| (inicio + 1..fin).contains(c))
        .collect();
    cortes.push(fin);
    cortes.sort_unstable();
    cortes.dedup();
    let mut desde = inicio;
    for corte in cortes {
        let clase = trozos.iter().find(|(r, _)| r.contains(&desde));
        let marca = marcas.iter().find(|(r, _)| r.contains(&desde));
        let (color, fondo) = match marca {
            Some((_, true)) => (paleta.fondo, Some(paleta.advertencia)),
            Some(_) => (paleta.texto, Some(paleta.primario_suave)),
            None => (color_de(clase.map(|(_, c)| *c), paleta), None),
        };
        agregar(
            trabajo,
            &parte[desde - inicio..corte - inicio],
            tamano,
            color,
            fondo,
        );
        desde = corte;
    }
}

fn color_de(clase: Option<Clase>, paleta: &Paleta) -> egui::Color32 {
    let ansi = |n| tema::legible(indexado(n, paleta), &[paleta.fondo, paleta.superficie]);
    match clase {
        None => paleta.texto,
        Some(Clase::Comentario) => paleta.texto_tenue,
        Some(Clase::Cadena) => ansi(2),
        Some(Clase::Numero) => ansi(3),
        Some(Clase::Clave) => ansi(5),
    }
}

fn mostrar_imagen(
    ui: &egui::Ui,
    area: Rect,
    respuesta: &egui::Response,
    textura: &egui::TextureHandle,
    medidas: (u32, u32),
    vista: &mut VistaDeImagen,
) {
    // A tamaño real, un píxel de la imagen es uno de la pantalla.
    let real = vec2(medidas.0 as f32, medidas.1 as f32) / ui.ctx().pixels_per_point();
    let cabe = area.shrink(8.0).size() / real;
    let ajustado = cabe.min_elem().clamp(0.001, 1.0);
    let actual = vista.zoom.unwrap_or(ajustado);
    if respuesta.double_clicked() {
        *vista = match vista.zoom {
            Some(_) => VistaDeImagen::default(),
            None => VistaDeImagen {
                zoom: Some(1.0),
                ..Default::default()
            },
        };
    } else if respuesta.dragged() {
        vista.zoom = Some(actual);
        vista.desplazamiento += respuesta.drag_delta();
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if let Some(puntero) = respuesta.hover_pos() {
        let factor = ui.input(|i| (i.smooth_scroll_delta.y / 200.0).exp() * i.zoom_delta());
        if factor != 1.0 {
            vista.acercar(actual, factor, puntero - area.center());
        }
    }
    let tamano = real * vista.zoom.unwrap_or(ajustado);
    // Siempre queda un trozo a la vista: si no, no habría de dónde agarrarla.
    let tope = ((area.size() + tamano) / 2.0 - Vec2::splat(32.0)).max(Vec2::ZERO);
    vista.desplazamiento = vista.desplazamiento.clamp(-tope, tope);
    let rect = Rect::from_center_size(area.center() + vista.desplazamiento, tamano);
    ui.painter_at(area).image(
        textura.id(),
        rect,
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn las_lineas_no_incluyen_el_salto_y_las_largas_se_recortan() {
        let texto = Texto::nuevo(format!("uno\r\n\ntres ñ\n{}", "é".repeat(MAX_ANCHO + 5)));
        assert_eq!(texto.lineas.len(), 4);
        assert_eq!(texto.linea(0), "uno");
        assert_eq!(texto.linea(1), "");
        assert_eq!(texto.linea(2), "tres ñ");
        assert_eq!(texto.linea(3).chars().count(), MAX_ANCHO);
        assert!(Texto::nuevo(String::new()).lineas.is_empty());
    }

    #[test]
    fn las_lineas_ajustadas_se_parten_por_los_espacios_sin_perder_nada() {
        let texto = Texto::nuevo("uno dos tres\n\nabcdefghij\n日本語日本語".to_owned());
        let filas = texto.repartir(8);
        let partes: Vec<&str> = filas
            .iter()
            .map(|f| &texto.entera(f.linea)[f.inicio..f.fin])
            .collect();
        assert_eq!(
            partes,
            ["uno dos ", "tres", "", "abcdefgh", "ij", "日本語日", "本語"]
        );
        assert_eq!(filas[1].linea, 0);
    }

    #[test]
    fn busca_sin_distinguir_tildes_ni_mayusculas() {
        let texto = Texto::nuevo("Canción canción\nnada\naaa".to_owned());
        let lugares = texto.buscar("CANCION");
        assert_eq!(lugares, [(0, 0..8), (0, 9..17)]);
        // Lo encontrado no se solapa.
        assert_eq!(texto.buscar("aa"), [(2, 0..2)]);
        assert!(texto.buscar("").is_empty());
    }

    #[test]
    fn una_linea_dibujada_conserva_su_texto_con_colores_y_marcas() {
        let texto = Texto::de_archivo("let añ = \"x\"; // fin".to_owned(), Path::new("a.rs"));
        let mut trabajo = egui::text::LayoutJob::default();
        let parte = &texto.entera(0)[4..];
        let marcas = [(5..8, true), (12..14, false)];
        let trozos = texto.trozos(0);
        assert!(!trozos.is_empty());
        let paleta = &tema::PALETA_OSCURA;
        agregar_linea(&mut trabajo, parte, 4, &trozos, &marcas, paleta, 14.0);
        assert_eq!(trabajo.text, parte);
        assert!(trabajo.sections.len() > 4);
    }

    #[test]
    fn lee_utf8_y_utf16_y_descarta_binarios() {
        assert_eq!(decodificar("\u{feff}año".into()), "año");
        assert_eq!(decodificar(vec![0xff, 0xfe, b'a', 0, 0xf1, 0, b'x']), "añ");
        assert_eq!(decodificar(vec![0xfe, 0xff, 0, b'a']), "a");
        assert_eq!(decodificar(vec![b'a', 0xf1]), "a\u{fffd}");
        assert!(!parece_texto(b"MZ\0\0"));
        assert!(parece_texto(&[0xff, 0xfe, b'a', 0]));
    }

    #[test]
    fn una_imagen_grande_se_reduce_y_una_danada_no_se_abre() {
        let mut png = Vec::new();
        image::DynamicImage::new_rgba8(40, 10)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let Ok(Leido::Imagen { imagen, medidas }) = leer_imagen(&png, 20) else {
            panic!("no se leyó la imagen");
        };
        assert_eq!(medidas, (40, 10));
        assert_eq!(imagen.resolution(), [20, 5]);
        assert!(leer_imagen(&png[..30], 20).is_err());

        // Pocos bytes que dicen medir 60000 × 60000: serían 14 GB en memoria.
        let mut enorme = b"GIF89a\x60\xea\x60\xea\x80\0\0\0\0\0\xff\xff\xff".to_vec();
        enorme.extend(b",\0\0\0\0\x60\xea\x60\xea\0\x02\x02L\x01\0;");
        assert!(leer_imagen(&enorme, 20).is_err());
    }

    #[test]
    fn el_zoom_deja_quieto_el_punto_bajo_el_puntero() {
        let mut vista = VistaDeImagen::default();
        let puntero = vec2(30.0, -10.0);
        vista.acercar(1.0, 2.0, puntero);
        assert_eq!(vista.zoom, Some(2.0));
        assert_eq!(vista.desplazamiento, vec2(-30.0, 10.0));
        vista.acercar(2.0, 0.5, puntero);
        assert_eq!(vista.desplazamiento, Vec2::ZERO);
    }
}
