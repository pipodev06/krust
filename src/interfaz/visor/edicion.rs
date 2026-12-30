//! Cambiar un archivo de texto desde el visor. Conserva su codificación y sus finales de línea, y
//! no pisa lo que otro programa haya guardado entretanto.

use std::path::Path;

use eframe::egui;
use eframe::egui::text::LayoutJob;

use super::colores::{self, Estado, Idioma};
use crate::interfaz::tema::Paleta;

/// Con más, escribir se notaría lento.
pub const MAXIMO: usize = 512 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Codificacion {
    Utf8,
    Utf8ConMarca,
    Utf16Le,
    Utf16Be,
}

/// Cómo estaba escrito el archivo, para dejarlo igual.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Formato {
    codificacion: Codificacion,
    /// Las líneas terminan en `\r\n`.
    crlf: bool,
}

/// El texto con `\n` y cómo volver a escribirlo. Falla si al guardarlo no quedaría igual.
fn abrir(bytes: &[u8]) -> Result<(String, Formato), String> {
    let codificacion = match bytes {
        [0xef, 0xbb, 0xbf, ..] => Codificacion::Utf8ConMarca,
        [0xff, 0xfe, ..] => Codificacion::Utf16Le,
        [0xfe, 0xff, ..] => Codificacion::Utf16Be,
        _ => Codificacion::Utf8,
    };
    let original = super::decodificar(bytes.to_vec());
    let formato = Formato {
        codificacion,
        crlf: original.contains("\r\n"),
    };
    let texto = original.replace("\r\n", "\n");
    if escribir(&texto, formato) == bytes {
        return Ok((texto, formato));
    }
    // Se distingue por qué, para que se pueda arreglar.
    let parejos = Formato {
        crlf: false,
        ..formato
    };
    Err(if escribir(&original, parejos) == bytes {
        "Mezcla dos tipos de final de línea: al guardarlo cambiarían líneas que no tocaste. \
         Ábrelo con otro editor."
            .to_owned()
    } else {
        "No está en UTF-8 ni en UTF-16: al guardarlo se perderían caracteres. Ábrelo con otro \
         editor."
            .to_owned()
    })
}

fn escribir(texto: &str, formato: Formato) -> Vec<u8> {
    let texto = if formato.crlf {
        texto.replace('\n', "\r\n")
    } else {
        texto.to_owned()
    };
    let en_utf16 = |marca: [u8; 2], a_bytes: fn(u16) -> [u8; 2]| {
        let unidades = texto.encode_utf16().flat_map(a_bytes);
        marca.into_iter().chain(unidades).collect()
    };
    match formato.codificacion {
        Codificacion::Utf8 => texto.into_bytes(),
        Codificacion::Utf8ConMarca => [&[0xef, 0xbb, 0xbf], texto.as_bytes()].concat(),
        Codificacion::Utf16Le => en_utf16([0xff, 0xfe], u16::to_le_bytes),
        Codificacion::Utf16Be => en_utf16([0xfe, 0xff], u16::to_be_bytes),
    }
}

/// Lo que inserta Tab: lo que ya usa el archivo para sangrar.
fn sangria(texto: &str, idioma: Option<&'static Idioma>) -> &'static str {
    let lineas = || texto.lines().take(2_000);
    let menor = lineas()
        .map(|l| l.len() - l.trim_start_matches(' ').len())
        .filter(|n| *n >= 2)
        .min();
    if lineas().any(|l| l.starts_with('\t')) {
        "\t"
    } else {
        match menor {
            Some(2 | 3) => "  ",
            Some(_) => "    ",
            None if idioma.is_some() => "    ",
            None => "\t",
        }
    }
}

/// Lo que hay que preguntar o contar antes de seguir.
#[derive(Clone, PartialEq, Debug)]
pub enum Duda {
    /// Se quiso salir con cambios. `cerrar`: también cerrar el visor.
    SinGuardar {
        cerrar: bool,
    },
    /// Otro programa lo cambió o lo borró desde que se abrió.
    Cambio,
    Error(String),
}

pub struct Edicion {
    borrador: String,
    /// Lo que se leyó del disco o se guardó por última vez.
    en_disco: Vec<u8>,
    guardado: String,
    formato: Formato,
    idioma: Option<&'static Idioma>,
    sangria: &'static str,
    pub duda: Option<Duda>,
    pub enfocar: bool,
    /// Último texto dibujado con sus colores, y con qué ancho, tamaño y fondo.
    trabajo: Option<(String, (f32, f32, egui::Color32), LayoutJob)>,
}

impl Edicion {
    pub fn nueva(ruta: &Path, idioma: Option<&'static Idioma>) -> Result<Self, String> {
        let en_disco = super::leer_hasta(ruta, MAXIMO as u64 + 1)
            .map_err(|e| format!("No se pudo leer: {e}"))?;
        if en_disco.len() > MAXIMO {
            return Err(format!(
                "Pesa más de {} KB. Edítalo con otro programa.",
                MAXIMO / 1024
            ));
        }
        let (texto, formato) = abrir(&en_disco)?;
        Ok(Self {
            sangria: sangria(&texto, idioma),
            guardado: texto.clone(),
            borrador: texto,
            en_disco,
            formato,
            idioma,
            duda: None,
            enfocar: true,
            trabajo: None,
        })
    }

    #[cfg(test)]
    pub fn escribir_en_pruebas(&mut self, texto: &str) {
        self.borrador.push_str(texto);
    }

    /// La de lo último que se leyó o se guardó.
    pub fn suma(&self) -> String {
        crate::configuracion::remoto::suma(&self.en_disco)
    }

    pub fn hay_cambios(&self) -> bool {
        self.borrador != self.guardado
    }

    /// Guarda. Sin `aunque_cambiara`, solo si el archivo sigue como se leyó. Devuelve si se pudo.
    pub fn guardar(&mut self, ruta: &Path, aunque_cambiara: bool) -> bool {
        self.duda = None;
        if !aunque_cambiara {
            let limite = self.en_disco.len() as u64 + 1;
            if super::leer_hasta(ruta, limite).ok().as_ref() != Some(&self.en_disco) {
                self.duda = Some(Duda::Cambio);
                return false;
            }
        }
        let bytes = escribir(&self.borrador, self.formato);
        // Sobre el mismo archivo: así conserva sus permisos y, si es un enlace, sigue siéndolo.
        if let Err(error) = std::fs::write(ruta, &bytes) {
            self.duda = Some(Duda::Error(match error.kind() {
                std::io::ErrorKind::PermissionDenied => {
                    "No se guardó: Windows no dio permiso. Si es un archivo del sistema, ábrelo en \
                     una ventana de administrador."
                        .to_owned()
                }
                _ => format!("No se guardó: {error}"),
            }));
            return false;
        }
        self.en_disco = bytes;
        self.guardado.clone_from(&self.borrador);
        true
    }

    /// El campo para escribir, con los números de línea a la izquierda.
    pub fn mostrar(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        tamano: f32,
        ajustar: bool,
        teclado: bool,
    ) {
        let fuente = egui::FontId::monospace(tamano);
        let (alto, cifra) = super::medidas_de_fila(ui, &fuente);
        let lineas = self.borrador.bytes().filter(|b| *b == b'\n').count() + 1;
        let margen = lineas.to_string().len() as f32 * cifra + 12.0;
        let id = ui.scope_id().with("editor");
        // egui escribiría siempre un tabulador, que en Python o YAML estropea el archivo.
        if teclado && ui.memory(|m| m.has_focus(id)) {
            let sangria = self.sangria;
            ui.input_mut(|i| {
                for evento in &mut i.events {
                    if let egui::Event::Key {
                        key: egui::Key::Tab,
                        pressed: true,
                        modifiers,
                        ..
                    } = evento
                        && modifiers.is_none()
                    {
                        *evento = egui::Event::Text(sangria.to_owned());
                    }
                }
            });
        }
        // La primera vez, egui pondría el cursor al final del archivo.
        if egui::text_edit::TextEditState::load(ui.ctx(), id).is_none() {
            let mut estado = egui::text_edit::TextEditState::default();
            let inicio = egui::text::CCursor::default();
            let rango = egui::text::CCursorRange::one(inicio);
            estado.cursor.set_char_range(Some(rango));
            estado.store(ui.ctx(), id);
        }
        let (idioma, trabajo) = (self.idioma, &mut self.trabajo);
        let mut disponer = |ui: &egui::Ui, texto: &dyn egui::TextBuffer, ancho: f32| {
            let ancho = if ajustar { ancho } else { f32::INFINITY };
            let texto = texto.as_str();
            let clave = (ancho, tamano, paleta.fondo);
            if trabajo
                .as_ref()
                .is_none_or(|(t, c, _)| t != texto || *c != clave)
            {
                let mut nuevo = colorear(texto, idioma, paleta, tamano);
                nuevo.wrap.max_width = ancho;
                for seccion in &mut nuevo.sections {
                    seccion.format.line_height = Some(alto);
                    seccion.format.valign = egui::Align::Center;
                }
                *trabajo = Some((texto.to_owned(), clave, nuevo));
            }
            let listo = trabajo.as_ref().map(|(_, _, t)| t.clone());
            ui.fonts_mut(|f| f.layout_job(listo.unwrap_or_default()))
        };
        let zona = if ajustar {
            egui::ScrollArea::vertical()
        } else {
            egui::ScrollArea::both()
        };
        zona.auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(margen);
                let ancho = if ajustar {
                    ui.available_width() - 14.0
                } else {
                    f32::INFINITY
                };
                let salida = egui::TextEdit::multiline(&mut self.borrador)
                    .id(id)
                    .font(fuente.clone())
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .desired_width(ancho)
                    .desired_rows(1)
                    .lock_focus(true)
                    .layouter(&mut disponer)
                    .show(ui);
                if std::mem::take(&mut self.enfocar) {
                    salida.response.request_focus();
                }
                // Los números, solo de las filas que se ven.
                let visible = ui.clip_rect().y_range();
                let (mut numero, mut empieza) = (1, true);
                for fila in &salida.galley.rows {
                    let y = salida.galley_pos.y + fila.pos.y;
                    if empieza && y <= visible.max && y + fila.row.size.y >= visible.min {
                        ui.painter().text(
                            egui::pos2(salida.galley_pos.x - 12.0, y + fila.row.size.y / 2.0),
                            egui::Align2::RIGHT_CENTER,
                            numero,
                            fuente.clone(),
                            paleta.texto_tenue,
                        );
                    }
                    empieza = fila.ends_with_newline;
                    numero += usize::from(empieza);
                }
            });
        });
    }
}

fn colorear(
    texto: &str,
    idioma: Option<&'static Idioma>,
    paleta: &Paleta,
    tamano: f32,
) -> LayoutJob {
    let mut trabajo = LayoutJob::default();
    let mut estado = Estado::Nada;
    for linea in texto.split_inclusive('\n') {
        let util = linea.trim_end_matches('\n');
        let mut trozos = Vec::new();
        if let Some(idioma) = idioma
            && util.len() <= super::MAX_CON_COLOR
        {
            (trozos, estado) = colores::colorear(idioma, util, estado);
        }
        super::agregar_linea(&mut trabajo, util, 0, &trozos, &[], paleta, tamano);
        if util.len() < linea.len() {
            super::agregar(&mut trabajo, "\n", tamano, paleta.texto, None);
        }
    }
    trabajo
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn en_archivo(nombre: &str, bytes: &[u8]) -> std::path::PathBuf {
        let ruta = std::env::temp_dir().join(format!("krust-{nombre}-{}", std::process::id()));
        std::fs::write(&ruta, bytes).unwrap();
        ruta
    }

    #[test]
    fn conserva_la_codificacion_y_los_finales_de_linea() {
        for bytes in [
            b"uno\r\ndos\r\n".to_vec(),
            b"uno\ndos".to_vec(),
            "\u{feff}año\r\n".as_bytes().to_vec(),
            b"\xff\xfea\0\r\0\n\0".to_vec(),
            b"\xfe\xff\0a\0\n".to_vec(),
            Vec::new(),
        ] {
            let (texto, formato) = abrir(&bytes).unwrap();
            assert!(!texto.contains('\r') && !texto.contains('\u{feff}'));
            assert_eq!(escribir(&texto, formato), bytes);
        }
    }

    #[test]
    fn no_edita_lo_que_cambiaria_al_guardarlo() {
        assert!(abrir(b"a\xf1o").unwrap_err().contains("UTF-8"));
        assert!(abrir(b"\xff\xfea\0b").is_err());
        assert!(abrir(b"a\r\nb\nc").unwrap_err().contains("final de línea"));
    }

    #[test]
    fn no_pisa_lo_que_guardo_otro_programa() {
        let ruta = en_archivo("editar", b"CLAVE=1\r\n");
        let mut e = Edicion::nueva(&ruta, None).unwrap();
        assert!(!e.hay_cambios());
        e.borrador.push_str("OTRA=2\n");
        assert!(e.hay_cambios() && e.guardar(&ruta, false) && !e.hay_cambios());
        assert_eq!(std::fs::read(&ruta).unwrap(), b"CLAVE=1\r\nOTRA=2\r\n");

        // Uno que solo agregó algo al final también cuenta.
        std::fs::write(&ruta, b"CLAVE=1\r\nOTRA=2\r\nx").unwrap();
        e.borrador.push('y');
        assert!(!e.guardar(&ruta, false));
        assert_eq!(e.duda, Some(Duda::Cambio));
        assert!(std::fs::read(&ruta).unwrap().ends_with(b"x"));
        assert!(e.hay_cambios());
        assert!(e.guardar(&ruta, true));
        assert!(std::fs::read(&ruta).unwrap().ends_with(b"y"));

        std::fs::remove_file(&ruta).unwrap();
        assert!(!e.guardar(&ruta, false), "lo borraron");
    }

    #[test]
    fn tab_usa_la_sangria_del_archivo() {
        let python = colores::idioma_de("py");
        assert_eq!(sangria("a:\n  b\n    c", None), "  ");
        assert_eq!(sangria("def a():\n    b\n", python), "    ");
        assert_eq!(sangria("a\n\tb", python), "\t");
        assert_eq!(sangria("", python), "    ");
    }
}
