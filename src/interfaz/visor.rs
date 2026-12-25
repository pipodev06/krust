//! Visor de archivos: un panel de solo lectura para texto e imágenes, junto a la terminal.

use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};

use eframe::egui::{self, ColorImage, Rect, Vec2, vec2};
use egui_phosphor::regular as iconos;

use super::botones::{self, Boton};
use super::consulta::Consulta;
use super::enlaces::{self, Destino, Editor};
use super::lateral::{self, Salida};
use super::tema::Paleta;

const MAX_TEXTO: u64 = 5 * 1024 * 1024;
const MAX_IMAGEN: u64 = 50 * 1024 * 1024;
/// Memoria que puede ocupar una imagen descomprimida: un archivo pequeño puede declarar millones
/// de píxeles.
const MAX_DESCOMPRIMIDA: u64 = 256 * 1024 * 1024;
/// Caracteres que se dibujan de una línea: las de un archivo minificado no caben en una textura.
const MAX_ANCHO: usize = 2_000;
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
        Self { texto, lineas }
    }

    /// Lo que se dibuja de una línea, contando desde cero.
    fn linea(&self, indice: usize) -> &str {
        let linea = &self.texto[self.lineas[indice].clone()];
        match linea.char_indices().nth(MAX_ANCHO) {
            Some((corte, _)) => &linea[..corte],
            None => linea,
        }
    }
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
        Ok(Leido::Texto(Texto::nuevo(decodificar(bytes))))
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
}

pub struct Visor {
    ruta: PathBuf,
    linea: Option<u32>,
    /// Panel desde el que se abrió: recibe el foco al cerrar.
    pub origen: Option<usize>,
    contenido: Contenido,
    editores: Consulta<Vec<Editor>>,
    tenia_foco: bool,
}

impl Visor {
    pub fn nuevo(
        ctx: &egui::Context,
        ruta: PathBuf,
        linea: Option<u32>,
        origen: Option<usize>,
    ) -> Self {
        Self {
            contenido: Self::pedir(ctx, &ruta),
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

    pub fn nombre(&self) -> String {
        self.ruta
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Carpeta del archivo.
    pub fn carpeta(&self) -> Option<String> {
        self.ruta.parent().map(|c| c.to_string_lossy().into_owned())
    }

    fn recoger(&mut self, ctx: &egui::Context) {
        let Contenido::Leyendo(consulta) = &mut self.contenido else {
            return;
        };
        let Some(leido) = consulta.tomar() else {
            return;
        };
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

    /// Dibuja el visor en `rect`. Con `teclado`, las flechas lo recorren y Escape lo cierra.
    pub fn mostrar(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        paleta: &Paleta,
        tamano_fuente: f32,
        teclado: bool,
        editor_propio: bool,
    ) -> Option<Pedido> {
        let ctx = ui.ctx().clone();
        self.recoger(&ctx);
        ui.painter().rect_filled(rect, 0.0, paleta.fondo);
        let (cabecera, cuerpo) =
            rect.split_top_bottom_at_y(rect.min.y + ui.spacing().interact_size.y + 8.0);
        let mut pedido = self.cabecera(ui, cabecera, paleta, editor_propio);

        // Al recibir el foco se lo quita a la terminal; después, Tab recorre los botones.
        let respuesta = ui.interact(
            cuerpo,
            ui.scope_id().with("cuerpo"),
            egui::Sense::click_and_drag(),
        );
        if teclado && !self.tenia_foco {
            respuesta.request_focus();
        }
        self.tenia_foco = teclado;
        if teclado && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            pedido = Some(Pedido::Cerrar);
        }

        let mut dentro = ui.new_child(egui::UiBuilder::new().max_rect(cuerpo.shrink(8.0)));
        dentro.set_clip_rect(cuerpo.intersect(ui.clip_rect()));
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
                let marcada = self.linea.map(|l| l.saturating_sub(1) as usize);
                // Cada archivo recuerda su posición; si no, uno nuevo se abriría donde quedó el otro.
                dentro.push_id(&self.ruta, |ui| {
                    mostrar_texto(
                        ui,
                        texto,
                        marcada,
                        ir_a.take(),
                        paleta,
                        tamano_fuente,
                        teclado,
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

    fn cabecera(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        paleta: &Paleta,
        editor_propio: bool,
    ) -> Option<Pedido> {
        /// Lo que se reserva para el nombre del archivo antes de quitar el texto de los botones.
        const PARA_EL_NOMBRE: f32 = 110.0;
        let mut pedido = None;
        ui.painter().rect_filled(rect, 0.0, paleta.superficie);
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(8.0, 0.0)))
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let ui = &mut ui;
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing.x = 4.0;
        let cerrar = Boton::nuevo(iconos::X, "Cerrar").ayuda("Esc");
        let abrir = Boton::nuevo(iconos::ARROW_SQUARE_OUT, "Abrir con");
        let recargar = Boton::nuevo(iconos::ARROW_CLOCKWISE, "Recargar").ayuda("Leerlo de nuevo");
        let copiar = Boton::nuevo(iconos::COPY, "Copiar").ayuda("Copiar todo");
        let ajustar = Boton::nuevo(iconos::CORNERS_OUT, "Ajustar").ayuda("Que quepa en el panel");
        let real = Boton::nuevo(iconos::MAGNIFYING_GLASS, "Tamaño real");
        // Del que más falta hace que se lea al que se reconoce solo.
        let mut orden = match self.contenido {
            Contenido::Imagen { .. } => vec![&real, &ajustar],
            _ => vec![&copiar],
        };
        orden.extend([&abrir, &recargar, &cerrar]);
        let con_texto = botones::cuantos_con_texto(ui, &orden, PARA_EL_NOMBRE);
        let cabe = |lugar: usize| con_texto >= orden.len() - lugar;
        let (sin_cerrar, sin_recargar, sin_abrir) = (!cabe(0), !cabe(1), !cabe(2));
        let (sin_propio, sin_real) = (!cabe(3), con_texto == 0);
        if cerrar.angosto(sin_cerrar).mostrar(ui).clicked() {
            pedido = Some(Pedido::Cerrar);
        }
        let destino = Destino::Archivo {
            ruta: self.ruta.clone(),
            linea: self.linea,
            columna: None,
        };
        let editores = self.editores.revisar().and_then(Option::as_ref);
        abrir.angosto(sin_abrir).menu(ui, |ui| {
            if let Some(s) = lateral::menu_abrir_con(ui, editores, editor_propio, &destino) {
                pedido = Some(Pedido::Abrir(s));
            }
        });
        if recargar.angosto(sin_recargar).mostrar(ui).clicked() {
            self.contenido = Self::pedir(ui.ctx(), &self.ruta);
        }
        let mut detalle = None;
        match &mut self.contenido {
            Contenido::Imagen { medidas, vista, .. } => {
                if ajustar.angosto(sin_propio).mostrar(ui).clicked() {
                    *vista = VistaDeImagen::default();
                }
                if real.angosto(sin_real).mostrar(ui).clicked() {
                    *vista = VistaDeImagen {
                        zoom: Some(1.0),
                        ..Default::default()
                    };
                }
                detalle = Some(format!("{} × {}", medidas.0, medidas.1));
            }
            Contenido::Texto { texto, .. } => {
                if copiar.angosto(sin_propio).mostrar(ui).clicked() {
                    ui.ctx().copy_text(texto.texto.clone());
                }
                detalle = Some(match texto.lineas.len() {
                    1 => "1 línea".to_owned(),
                    n => format!("{n} líneas"),
                });
            }
            Contenido::Leyendo(_) | Contenido::Error(_) => {}
        }
        if let Some(detalle) = detalle.filter(|_| ui.available_width() > PARA_EL_NOMBRE + 60.0) {
            ui.weak(detalle);
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(self.nombre()).truncate())
                .on_hover_text(self.ruta.to_string_lossy());
        });
        pedido
    }
}

fn mostrar_texto(
    ui: &mut egui::Ui,
    texto: &Texto,
    marcada: Option<usize>,
    ir_a: Option<usize>,
    paleta: &Paleta,
    tamano_fuente: f32,
    teclado: bool,
) {
    ui.spacing_mut().item_spacing = vec2(12.0, 0.0);
    let fuente = egui::FontId::monospace(tamano_fuente);
    let (alto, ancho_cifra) =
        ui.fonts_mut(|f| (f.row_height(&fuente).ceil(), f.glyph_width(&fuente, '0')));
    let total = texto.lineas.len();
    let margen = total.to_string().len() as f32 * ancho_cifra;
    let visible = ui.available_height();
    let mut zona = egui::ScrollArea::both().auto_shrink([false, false]);
    if let Some(linea) = ir_a {
        let arriba = linea.min(total) as f32 * alto - visible / 3.0;
        zona = zona.vertical_scroll_offset(arriba.max(0.0));
    }
    let paso = if teclado {
        ui.input(|i| {
            let pulsada = |tecla| i.num_presses(tecla) as f32;
            let vertical = (pulsada(egui::Key::ArrowUp) - pulsada(egui::Key::ArrowDown)) * alto
                + (pulsada(egui::Key::PageUp) - pulsada(egui::Key::PageDown)) * (visible - alto)
                + (pulsada(egui::Key::Home) - pulsada(egui::Key::End)) * total as f32 * alto;
            let horizontal = pulsada(egui::Key::ArrowLeft) - pulsada(egui::Key::ArrowRight);
            vec2(horizontal * ancho_cifra * 4.0, vertical)
        })
    } else {
        Vec2::ZERO
    };
    zona.show_rows(ui, alto, total, |ui, filas| {
        if paso != Vec2::ZERO {
            ui.scroll_with_delta(paso);
        }
        for fila in filas {
            ui.horizontal(|ui| {
                ui.set_height(alto);
                if marcada == Some(fila) {
                    let visible = ui.clip_rect().x_range();
                    let franja = Rect::from_x_y_ranges(visible, ui.max_rect().y_range());
                    ui.painter().rect_filled(franja, 2.0, paleta.primario_suave);
                }
                let (numero, _) = ui.allocate_exact_size(vec2(margen, alto), egui::Sense::hover());
                ui.painter().text(
                    numero.right_top(),
                    egui::Align2::RIGHT_TOP,
                    fila + 1,
                    fuente.clone(),
                    paleta.texto_tenue,
                );
                let linea = egui::RichText::new(texto.linea(fila))
                    .font(fuente.clone())
                    .color(paleta.texto);
                ui.add(egui::Label::new(linea).selectable(true).extend());
            });
        }
    });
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
