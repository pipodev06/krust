//! Markdown con formato: títulos, listas, tablas, código y enlaces. No descarga nada: una imagen se
//! queda en su descripción, y un enlace solo se abre con un clic.

use std::path::{Path, PathBuf};

use eframe::egui;
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use super::colores::{self, Estado};
use crate::interfaz::enlaces::Destino;
use crate::interfaz::tema::Paleta;

/// Con más, armar la página en cada cuadro se notaría.
pub const MAXIMO: usize = 300 * 1024;

#[derive(Clone, PartialEq, Debug, Default)]
struct Tramo {
    texto: String,
    fuerte: bool,
    cursiva: bool,
    tachado: bool,
    codigo: bool,
    enlace: Option<String>,
}

type Linea = Vec<Tramo>;

#[derive(PartialEq, Debug)]
enum Bloque {
    Titulo(u8, Linea),
    Parrafo {
        /// Cuántas listas lo contienen.
        nivel: usize,
        /// `•`, `3.` o una casilla. Vacía en los párrafos que siguen al primero.
        vineta: String,
        cita: bool,
        linea: Linea,
    },
    Codigo {
        idioma: String,
        texto: String,
    },
    Tabla(Vec<Vec<Linea>>),
    Raya,
}

pub struct Pagina {
    bloques: Vec<Bloque>,
}

#[derive(Default)]
struct Lector {
    bloques: Vec<Bloque>,
    linea: Linea,
    fuerte: usize,
    cursiva: usize,
    tachado: usize,
    cita: usize,
    enlace: Option<String>,
    /// Siguiente número de cada lista abierta; `None` si lleva puntos.
    listas: Vec<Option<u64>>,
    vineta: String,
    codigo: Option<(String, String)>,
    tabla: Option<Vec<Vec<Linea>>>,
}

impl Lector {
    fn agregar(&mut self, texto: &str, codigo: bool) {
        self.linea.push(Tramo {
            texto: texto.to_owned(),
            fuerte: self.fuerte > 0,
            cursiva: self.cursiva > 0,
            tachado: self.tachado > 0,
            codigo,
            enlace: self.enlace.clone(),
        });
    }

    fn cerrar_parrafo(&mut self) {
        let linea = std::mem::take(&mut self.linea);
        if linea.iter().all(|t| t.texto.trim().is_empty()) && self.vineta.is_empty() {
            return;
        }
        self.bloques.push(Bloque::Parrafo {
            nivel: self.listas.len(),
            vineta: std::mem::take(&mut self.vineta),
            cita: self.cita > 0,
            linea,
        });
    }

    fn abrir(&mut self, etiqueta: Tag) {
        match etiqueta {
            Tag::Strong => self.fuerte += 1,
            Tag::Emphasis => self.cursiva += 1,
            Tag::Strikethrough => self.tachado += 1,
            Tag::BlockQuote(_) => self.cita += 1,
            Tag::Link { dest_url, .. } => self.enlace = Some(dest_url.into_string()),
            Tag::Image { .. } => self.agregar("Imagen: ", false),
            Tag::List(numero) => {
                // El texto del elemento que la contiene.
                if self.tabla.is_none() && (!self.linea.is_empty() || !self.vineta.is_empty()) {
                    self.cerrar_parrafo();
                }
                self.listas.push(numero);
            }
            Tag::Item => {
                self.vineta = match self.listas.last_mut() {
                    Some(Some(n)) => {
                        let vineta = format!("{n}.");
                        *n += 1;
                        vineta
                    }
                    _ => "•".to_owned(),
                };
            }
            Tag::CodeBlock(tipo) => {
                if !self.linea.is_empty() || !self.vineta.is_empty() {
                    self.cerrar_parrafo();
                }
                let idioma = match &tipo {
                    CodeBlockKind::Fenced(nombre) => nombre
                        .split([',', ' ', '{'])
                        .next()
                        .unwrap_or_default()
                        .to_lowercase(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.codigo = Some((idioma, String::new()));
            }
            Tag::Table(_) => self.tabla = Some(Vec::new()),
            Tag::TableHead | Tag::TableRow => {
                if let Some(tabla) = &mut self.tabla {
                    tabla.push(Vec::new());
                }
                self.fuerte += usize::from(etiqueta == Tag::TableHead);
            }
            _ => {}
        }
    }

    fn cerrar(&mut self, etiqueta: TagEnd) {
        match etiqueta {
            TagEnd::Strong => self.fuerte = self.fuerte.saturating_sub(1),
            TagEnd::Emphasis => self.cursiva = self.cursiva.saturating_sub(1),
            TagEnd::Strikethrough => self.tachado = self.tachado.saturating_sub(1),
            TagEnd::BlockQuote(_) => self.cita = self.cita.saturating_sub(1),
            TagEnd::Link => self.enlace = None,
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.cerrar_parrafo(),
            TagEnd::Item => {
                if !self.linea.is_empty() || !self.vineta.is_empty() {
                    self.cerrar_parrafo();
                }
            }
            TagEnd::List(_) => {
                self.listas.pop();
            }
            TagEnd::Heading(nivel) => {
                let linea = std::mem::take(&mut self.linea);
                let nivel = match nivel {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    _ => 4,
                };
                self.bloques.push(Bloque::Titulo(nivel, linea));
            }
            TagEnd::CodeBlock => {
                if let Some((idioma, texto)) = self.codigo.take() {
                    let texto = texto.trim_end_matches('\n').to_owned();
                    self.bloques.push(Bloque::Codigo { idioma, texto });
                }
            }
            TagEnd::TableCell => {
                let celda = std::mem::take(&mut self.linea);
                if let Some(fila) = self.tabla.as_mut().and_then(|t| t.last_mut()) {
                    fila.push(celda);
                }
            }
            TagEnd::TableHead => self.fuerte = self.fuerte.saturating_sub(1),
            TagEnd::Table => {
                if let Some(tabla) = self.tabla.take() {
                    self.bloques.push(Bloque::Tabla(tabla));
                }
            }
            _ => {}
        }
    }
}

/// Lo que se lee de un trozo de HTML: su texto, sin las etiquetas ni los comentarios.
fn sin_etiquetas(html: &str) -> String {
    let mut texto = String::new();
    let mut resto = html;
    while let Some(abre) = resto.find('<') {
        texto.push_str(&resto[..abre]);
        let cierra = if resto[abre..].starts_with("<!--") {
            resto[abre..].find("-->").map(|p| p + 3)
        } else {
            resto[abre..].find('>').map(|p| p + 1)
        };
        match cierra {
            Some(largo) => resto = &resto[abre + largo..],
            None => return texto,
        }
    }
    texto.push_str(resto);
    texto
}

impl Pagina {
    pub fn leer(texto: &str) -> Self {
        let opciones =
            Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
        let mut lector = Lector::default();
        for evento in Parser::new_ext(texto, opciones) {
            match evento {
                Event::Start(etiqueta) => lector.abrir(etiqueta),
                Event::End(etiqueta) => lector.cerrar(etiqueta),
                Event::Text(texto) => match &mut lector.codigo {
                    Some((_, codigo)) => codigo.push_str(&texto),
                    None => lector.agregar(&texto, false),
                },
                Event::Code(codigo) => lector.agregar(&codigo, true),
                Event::Html(html) | Event::InlineHtml(html) => {
                    let texto = sin_etiquetas(&html);
                    if !texto.trim().is_empty() {
                        lector.agregar(&texto, false);
                    }
                }
                Event::SoftBreak => lector.agregar(" ", false),
                Event::HardBreak => lector.agregar("\n", false),
                Event::Rule => lector.bloques.push(Bloque::Raya),
                Event::TaskListMarker(hecha) => {
                    use egui_phosphor::regular as iconos;
                    let casilla = if hecha {
                        iconos::CHECK_SQUARE
                    } else {
                        iconos::SQUARE
                    };
                    lector.vineta = casilla.to_owned();
                }
                _ => {}
            }
        }
        Self {
            bloques: lector.bloques,
        }
    }

    /// Dibuja la página. Devuelve el enlace en el que se hizo clic.
    pub fn mostrar(
        &self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        tamano: f32,
        paso: f32,
    ) -> Option<String> {
        /// Una línea más ancha cuesta leerla.
        const ANCHO: f32 = 860.0;
        let mut pulsado = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if paso != 0.0 {
                    ui.scroll_with_delta(egui::vec2(0.0, paso));
                }
                ui.set_max_width(ui.available_width().min(ANCHO));
                ui.spacing_mut().item_spacing.y = 8.0;
                // Si no, cada renglón mediría lo que un botón.
                ui.spacing_mut().interact_size.y = 0.0;
                for (n, bloque) in self.bloques.iter().enumerate() {
                    let elegido = ui
                        .push_id(n, |ui| dibujar(ui, bloque, paleta, tamano))
                        .inner;
                    pulsado = elegido.or(pulsado.take());
                }
                ui.add_space(24.0);
            });
        pulsado
    }
}

fn dibujar(ui: &mut egui::Ui, bloque: &Bloque, paleta: &Paleta, tamano: f32) -> Option<String> {
    match bloque {
        Bloque::Titulo(nivel, linea) => {
            let factor = match nivel {
                1 => 1.7,
                2 => 1.4,
                3 => 1.2,
                _ => 1.05,
            };
            ui.add_space(6.0);
            let pulsado = tramos(ui, linea, paleta, (tamano * factor).round());
            if *nivel <= 2 {
                raya(ui, paleta);
            }
            pulsado
        }
        Bloque::Parrafo {
            nivel,
            vineta,
            cita,
            linea,
        } => {
            let sangria = *nivel as f32 * 22.0 + if *cita { 16.0 } else { 0.0 };
            let fila = ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(sangria);
                if !vineta.is_empty() {
                    let marca = ui.painter().layout_no_wrap(
                        vineta.clone(),
                        egui::FontId::proportional(tamano),
                        paleta.texto_tenue,
                    );
                    let lugar = ui.cursor().min - egui::vec2(marca.size().x + 6.0, 0.0);
                    ui.painter().galley(lugar, marca, paleta.texto_tenue);
                }
                ui.vertical(|ui| tramos(ui, linea, paleta, tamano)).inner
            });
            if *cita {
                let rect = fila.response.rect;
                let trazo = egui::Stroke::new(3.0, paleta.borde);
                ui.painter().vline(rect.min.x + 4.0, rect.y_range(), trazo);
            }
            fila.inner
        }
        Bloque::Codigo { idioma, texto } => {
            egui::Frame::new()
                .fill(paleta.superficie)
                .stroke(egui::Stroke::new(1.0, paleta.borde))
                .corner_radius(6.0)
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::horizontal().show(ui, |ui| {
                        let trabajo = codigo(idioma, texto, paleta, tamano);
                        ui.add(egui::Label::new(trabajo).extend());
                    });
                });
            None
        }
        Bloque::Tabla(filas) => {
            let mut pulsado = None;
            let columnas = filas.iter().map(Vec::len).max().unwrap_or(0).max(1);
            egui::ScrollArea::horizontal().show(ui, |ui| {
                let ancho = (ui.available_width() / columnas as f32 - 16.0).max(90.0);
                egui::Grid::new("tabla")
                    .num_columns(columnas)
                    .striped(true)
                    .max_col_width(ancho)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        for fila in filas {
                            for celda in fila {
                                let elegido =
                                    ui.vertical(|ui| tramos(ui, celda, paleta, tamano)).inner;
                                pulsado = elegido.or(pulsado.take());
                            }
                            ui.end_row();
                        }
                    });
            });
            pulsado
        }
        Bloque::Raya => {
            raya(ui, paleta);
            None
        }
    }
}

fn raya(ui: &mut egui::Ui, paleta: &Paleta) {
    let tam = egui::vec2(ui.available_width(), 1.0);
    let (rect, _) = ui.allocate_exact_size(tam, egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, paleta.borde);
}

fn codigo(
    idioma: &str,
    texto: &str,
    paleta: &Paleta,
    tamano: f32,
) -> std::sync::Arc<egui::text::LayoutJob> {
    let mut trabajo = egui::text::LayoutJob::default();
    let idioma = colores::idioma_de(idioma);
    let mut estado = Estado::Nada;
    for (n, linea) in texto.lines().enumerate() {
        if n > 0 {
            super::agregar(&mut trabajo, "\n", tamano, paleta.texto, None);
        }
        let mut trozos = Vec::new();
        if let Some(idioma) = idioma {
            (trozos, estado) = colores::colorear(idioma, linea, estado);
        }
        super::agregar_linea(&mut trabajo, linea, 0, &trozos, &[], paleta, tamano);
    }
    trabajo.into()
}

/// Texto seguido, que pasa de línea donde haga falta.
fn tramos(ui: &mut egui::Ui, linea: &Linea, paleta: &Paleta, tamano: f32) -> Option<String> {
    let mut pulsado = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 4.0);
        for tramo in linea {
            let mut texto = egui::RichText::new(&tramo.texto).size(tamano);
            texto = match (&tramo.enlace, tramo.fuerte) {
                (Some(_), _) => texto.color(ui.visuals().hyperlink_color),
                // La fuente de la interfaz no tiene negrita: resalta porque lo demás va más suave.
                (None, true) => texto.color(paleta.texto),
                (None, false) => texto.color(paleta.texto.gamma_multiply(0.82)),
            };
            if tramo.codigo {
                texto = texto.monospace().background_color(paleta.superficie_2);
            }
            if tramo.cursiva {
                texto = texto.italics();
            }
            if tramo.tachado {
                texto = texto.strikethrough();
            }
            match &tramo.enlace {
                Some(enlace) => {
                    if ui.link(texto).on_hover_text(enlace).clicked() {
                        pulsado = Some(enlace.clone());
                    }
                }
                None => {
                    ui.label(texto);
                }
            }
        }
    });
    pulsado
}

/// A dónde lleva un enlace del archivo que está en `carpeta`. Solo páginas web y archivos.
pub fn destino_de(enlace: &str, carpeta: &Path) -> Option<Destino> {
    let minuscula = enlace.to_lowercase();
    if minuscula.starts_with("https://") || minuscula.starts_with("http://") {
        return Some(Destino::Url(enlace.to_owned()));
    }
    let ruta = enlace.split(['#', '?']).next().unwrap_or_default();
    // Un ancla de la misma página, u otro protocolo (una letra sola es un disco).
    let protocolo = ruta.split_once(':').is_some_and(|(p, _)| p.len() > 1);
    if ruta.is_empty() || protocolo {
        return None;
    }
    let ruta: PathBuf = carpeta.join(ruta.replace("%20", " "));
    Some(Destino::Archivo {
        ruta,
        linea: None,
        columna: None,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn junto(linea: &Linea) -> String {
        linea.iter().map(|t| t.texto.as_str()).collect()
    }

    #[test]
    fn lee_titulos_listas_tablas_y_codigo() {
        let pagina = Pagina::leer(
            "# Uno\n\ntexto **fuerte** y `x`\nsigue\n\n- a\n  1. b\n- [x] c\n\n| A | B |\n|--|--|\n| 1 | 2 |\n\n```rust,ignore\nlet a;\n```\n",
        );
        let resumen: Vec<String> = pagina
            .bloques
            .iter()
            .map(|b| match b {
                Bloque::Titulo(n, l) => format!("h{n} {}", junto(l)),
                Bloque::Parrafo {
                    nivel,
                    vineta,
                    linea,
                    ..
                } if vineta.chars().all(|c| c.is_ascii() || c == '•') => {
                    format!("p{nivel} {vineta} {}", junto(linea))
                }
                Bloque::Parrafo { nivel, linea, .. } => {
                    format!("p{nivel} casilla {}", junto(linea))
                }
                Bloque::Codigo { idioma, texto } => format!("{idioma}: {texto}"),
                Bloque::Tabla(filas) => format!("{}x{}", filas.len(), filas[0].len()),
                Bloque::Raya => "raya".to_owned(),
            })
            .collect();
        assert_eq!(
            resumen,
            [
                "h1 Uno",
                "p0  texto fuerte y x sigue",
                "p1 • a",
                "p2 1. b",
                "p1 casilla c",
                "2x2",
                "rust: let a;"
            ]
        );
    }

    #[test]
    fn el_html_deja_solo_su_texto() {
        assert_eq!(sin_etiquetas("<b>hola</b> <!-- <i>x --> fin"), "hola  fin");
        assert_eq!(sin_etiquetas("a < b"), "a ");
        assert!(
            Pagina::leer("<picture>\n<img src=\"x\">\n</picture>\n")
                .bloques
                .is_empty()
        );
    }

    #[test]
    fn los_enlaces_llevan_solo_a_paginas_y_archivos() {
        let carpeta = Path::new("base");
        assert!(matches!(
            destino_de("https://x.pe/#a", carpeta),
            Some(Destino::Url(u)) if u == "https://x.pe/#a"
        ));
        assert!(matches!(
            destino_de("doc/mi%20guia.md#uso", carpeta),
            Some(Destino::Archivo { ruta, .. }) if ruta == carpeta.join("doc/mi guia.md")
        ));
        for otro in [
            "#uso",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "mailto:a@b.c",
            "",
        ] {
            assert!(destino_de(otro, carpeta).is_none(), "{otro}");
        }
    }
}
