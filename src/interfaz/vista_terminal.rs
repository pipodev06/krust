//! Dibujo de la grilla de la terminal con fuente monoespaciada.

use std::collections::HashMap;

use super::bloques;
use super::enlaces::{self, Destino, Enlace};
use super::glifos;
use eframe::egui::{self, Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Stroke, Vec2};

use super::raton::{self, Accion, Boton, EventoRaton, Teclas};
use super::resaltado::Resaltador;
use super::tema::Paleta;
use crate::terminal::grilla::{
    CONTINUACION, Celda, Color, Estilo, FormaCursor, Grilla, ModoRaton, atributo,
};

/// Margen interior alrededor del texto (escala de 4 px).
const MARGEN_BARRA: f32 = 16.0;
/// Opciones de aspecto que vienen de la configuración.
pub struct Apariencia {
    pub tamano_fuente: f32,
    pub margen: f32,
    pub interlineado: f32,
    pub cursor_forma: FormaCursor,
    pub cursor_parpadeo: bool,
    /// Color para las palabras que interesan. En la pantalla alterna (vim, htop) no se usa.
    pub resaltador: Option<Resaltador>,
}

/// Coincidencia de búsqueda a resaltar, en coordenadas de la pantalla visible.
#[derive(Clone, Copy)]
pub struct Resaltado {
    pub fila: usize,
    pub columna: usize,
    pub largo: usize,
    pub actual: bool,
}

/// Medio ciclo del parpadeo del cursor, en segundos.
const MEDIO_PARPADEO: f64 = 0.53;

/// Columnas y filas que caben en el área dibujada.
pub struct Dimensiones {
    pub respuesta: egui::Response,
    pub columnas: usize,
    pub filas: usize,
}

/// Colores del cubo de 6 × 6 × 6 de la paleta de 256 colores.
const NIVELES_CUBO: [u8; 6] = [0, 95, 135, 175, 215, 255];

pub(super) fn indexado(indice: u8, paleta: &Paleta) -> Color32 {
    if let (Some(tabla), 0..=15) = (paleta.ansi16, indice) {
        return tabla[usize::from(indice)];
    }
    match indice {
        0..=7 => paleta.ansi(indice),
        8..=15 => paleta.ansi(indice - 8).lerp_to_gamma(paleta.texto, 0.3),
        16..=231 => {
            let n = (indice - 16) as usize;
            Color32::from_rgb(
                NIVELES_CUBO[n / 36],
                NIVELES_CUBO[(n / 6) % 6],
                NIVELES_CUBO[n % 6],
            )
        }
        232..=255 => {
            let nivel = 8 + 10 * (indice - 232);
            Color32::from_rgb(nivel, nivel, nivel)
        }
    }
}

fn resolver(color: Color, predeterminado: Color32, paleta: &Paleta) -> Color32 {
    match color {
        Color::Predeterminado => predeterminado,
        Color::Indexado(n) => indexado(n, paleta),
        Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

/// Cuánto se distinguen dos colores, según WCAG: de 1 (iguales) a 21 (blanco y negro).
fn contraste(uno: Color32, otro: Color32) -> f32 {
    let luz = |color: Color32| {
        let c = egui::Rgba::from(color);
        0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b() + 0.05
    };
    let (a, b) = (luz(uno), luz(otro));
    a.max(b) / a.min(b)
}

/// Colores finales de un estilo: (texto, fondo). El fondo es `None` si es el del tema.
///
/// Si el programa solo eligió el fondo, como las carpetas de `dir`, el texto del tema puede no
/// leerse encima: se usa blanco o negro.
fn colores_de(estilo: Estilo, paleta: &Paleta) -> (Color32, Option<Color32>) {
    let mut texto = resolver(estilo.primer_plano, paleta.texto, paleta);
    let fondo = match estilo.fondo {
        Color::Predeterminado => None,
        otro => Some(resolver(otro, paleta.fondo, paleta)),
    };
    if let Some(fondo) = fondo
        && estilo.primer_plano == Color::Predeterminado
        && !estilo.tiene(atributo::INVERSO)
        && contraste(texto, fondo) < 4.5
    {
        let negro_gana = contraste(Color32::BLACK, fondo) >= contraste(Color32::WHITE, fondo);
        texto = if negro_gana {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
    }
    let (mut texto, fondo) = if estilo.tiene(atributo::INVERSO) {
        (fondo.unwrap_or(paleta.fondo), Some(texto))
    } else {
        (texto, fondo)
    };
    if estilo.tiene(atributo::TENUE) {
        texto = texto.lerp_to_gamma(fondo.unwrap_or(paleta.fondo), 0.5);
    }
    (texto, fondo)
}

/// El texto se distingue del fondo. Un programa puede esconder lo que escribe dándole su color.
pub(super) fn se_lee(estilo: Estilo, paleta: &Paleta) -> bool {
    let (texto, fondo) = colores_de(estilo, paleta);
    contraste(texto, fondo.unwrap_or(paleta.fondo)) >= 1.5
}

/// Dibuja la grilla ocupando todo el espacio disponible y devuelve cuántas
/// columnas y filas caben.
pub fn dibujar(
    ui: &mut egui::Ui,
    grilla: &mut Grilla,
    paleta: &Paleta,
    apariencia: &Apariencia,
    estado: &mut EstadoVista,
    enfocado: bool,
) -> Dimensiones {
    let fuente = FontId::monospace(apariencia.tamano_fuente);
    let ancho_celda = ui
        .painter()
        .layout_no_wrap("M".to_owned(), fuente.clone(), paleta.texto)
        .size()
        .x;
    let alto_celda = (apariencia.tamano_fuente * apariencia.interlineado).round();
    let familia = egui::FontFamily::Name(super::fuentes::NEGRITA.into());
    let fuente_negrita = ui.fonts_mut(|f| {
        let hay = f.definitions().families.contains_key(&familia);
        let id = FontId::new(apariencia.tamano_fuente, familia);
        // Con otro ancho, el texto se saldría de sus celdas.
        (hay && (f.glyph_width(&id, 'M') - f.glyph_width(&fuente, 'M')).abs() < 0.05).then_some(id)
    });

    let (id, area) = ui.allocate_space(ui.available_size());
    // Con el que da egui, al cambiar de pestaña el foco pasaría al control que ocupe su lugar.
    let respuesta = ui.interact(area, id.with("terminal"), Sense::click_and_drag());
    let pintor = ui.painter_at(area);
    pintor.rect_filled(area, 0.0, paleta.fondo);

    let origen = area.min + Vec2::splat(apariencia.margen);
    let util = area.size() - Vec2::splat(apariencia.margen * 2.0);
    let dimensiones = Dimensiones {
        respuesta: respuesta.clone(),
        columnas: (util.x / ancho_celda).floor().max(0.0) as usize,
        filas: (util.y / alto_celda).floor().max(0.0) as usize,
    };

    let columnas = dimensiones.columnas.min(grilla.columnas);
    let filas = dimensiones.filas.min(grilla.filas);

    if respuesta.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    let mut enlace_subrayado = None;
    if columnas > 0 && filas > 0 {
        let g = Geometria {
            area,
            origen,
            ancho_celda,
            alto_celda,
            columnas,
            filas,
        };
        let enlace = enlace_bajo_el_puntero(ui, grilla, &g);
        if let Some((_, destino, _)) = &enlace {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if respuesta.clicked() {
                estado.abrir = Some(destino.clone());
            }
        }
        enlace_subrayado = enlace
            .as_ref()
            .map(|(e, _, superior)| (e.clone(), *superior));
        manejar_rueda(ui, grilla, &g, estado);
        // Mayús fuerza la selección aunque el programa pida los eventos de ratón.
        let mayus = ui.input(|i| i.modifiers.shift);
        if respuesta.secondary_clicked() && (grilla.modo_raton == ModoRaton::Ninguno || mayus) {
            estado.clic_derecho = true;
        }
        if enlace.is_some() {
            // Con Ctrl sobre un enlace el clic lo abre: el programa y la selección no lo ven.
            estado.boton = None;
        } else if grilla.modo_raton != ModoRaton::Ninguno && !mayus {
            reportar_raton(ui, grilla, &g, estado);
        } else {
            estado.boton = None;
            manejar_raton(ui, &respuesta, grilla, &g);
        }
    }

    // Un símbolo que viene de una fuente de respaldo puede tener otro ancho y correr el texto que
    // le sigue: se dibuja solo, en su celda.
    let mut desiguales: HashMap<char, bool> = HashMap::new();
    let mut es_desigual = |c: char| {
        !c.is_ascii()
            && *desiguales.entry(c).or_insert_with(|| {
                let ancho = ui.fonts_mut(|f| f.glyph_width(&fuente, c));
                (ancho - ancho_celda).abs() > 0.05
            })
    };
    for fila in 0..filas {
        let y = origen.y + fila as f32 * alto_celda;
        // Se agrupan celdas contiguas con el mismo estilo para dibujar menos textos.
        // Un carácter ancho (emoji, CJK) va solo: su glifo no siempre mide dos celdas.
        // Lo que falte al final está vacío y no se dibuja.
        let mut celdas = grilla.fila_visible(fila);
        if let Some(resaltador) = &apariencia.resaltador
            && !grilla.en_alterna()
        {
            resaltador.aplicar(&mut celdas);
        }
        let columnas = columnas.min(celdas.len());
        let es_ancho = |columna: usize| {
            celdas
                .get(columna + 1)
                .is_some_and(|c| c.caracter == CONTINUACION)
        };
        let mut columna = 0;
        while columna < columnas {
            if celdas[columna].caracter == CONTINUACION {
                columna += 1;
                continue;
            }
            let estilo = celdas[columna].estilo;
            let inicio = columna;
            let mut tramo = String::new();
            let primero = celdas[columna].caracter;
            if glifos::es_union(primero) {
                tramo.push(primero);
                columna += 1;
            } else if glifos::es_icono(primero) && !es_ancho(columna) {
                tramo.push(primero);
                columna += 1;
                // Con un espacio detrás, el icono lo aprovecha para verse más grande.
                let libre = |c: &Celda| c.caracter == ' ' && c.estilo == estilo;
                if columna < columnas && libre(&celdas[columna]) {
                    columna += 1;
                }
            } else if es_ancho(columna) {
                tramo.push(celdas[columna].caracter);
                columna += 2;
            } else {
                while columna < columnas {
                    let celda = celdas[columna];
                    let es_sencilla = celda.caracter != CONTINUACION
                        && !es_ancho(columna)
                        && !glifos::es_icono(celda.caracter)
                        && !glifos::es_union(celda.caracter);
                    if celda.estilo != estilo || !es_sencilla {
                        break;
                    }
                    let desigual = es_desigual(celda.caracter);
                    if desigual && !tramo.is_empty() {
                        break;
                    }
                    tramo.push(celda.caracter);
                    columna += 1;
                    if desigual {
                        break;
                    }
                }
            }

            let x = origen.x + inicio as f32 * ancho_celda;
            let ancho = (columna - inicio) as f32 * ancho_celda;
            let (color_texto, color_fondo) = colores_de(estilo, paleta);

            if let Some(fondo) = color_fondo {
                let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(ancho, alto_celda));
                pintor.rect_filled(rect, 0.0, fondo);
            }
            let lugar = Rect::from_min_size(Pos2::new(x, y), Vec2::new(ancho, alto_celda));
            if glifos::es_union(primero) {
                glifos::dibujar_union(&pintor, lugar, primero, color_texto);
            } else if glifos::es_icono(primero) {
                let con_espacio = columna - inicio == 2 && !es_ancho(inicio);
                let lugar = if con_espacio {
                    glifos::con_aire(lugar)
                } else {
                    lugar
                };
                glifos::dibujar_icono(&pintor, lugar, primero, &fuente, color_texto);
            } else if !tramo.trim().is_empty() {
                let posicion = Pos2::new(x, y);
                let negrita = fuente_negrita
                    .as_ref()
                    .filter(|_| estilo.tiene(atributo::NEGRITA));
                pintor.text(
                    posicion,
                    Align2::LEFT_TOP,
                    &tramo,
                    negrita.unwrap_or(&fuente).clone(),
                    color_texto,
                );
                if estilo.tiene(atributo::NEGRITA) && negrita.is_none() {
                    // La fuente no tiene variante en negrita: se simula repitiendo el trazo.
                    let desplazada = posicion + Vec2::new(0.6, 0.0);
                    pintor.text(
                        desplazada,
                        Align2::LEFT_TOP,
                        &tramo,
                        fuente.clone(),
                        color_texto,
                    );
                }
            }
            let trazo = Stroke::new(1.0, color_texto);
            if estilo.tiene(atributo::SUBRAYADO) {
                let linea = y + alto_celda - 2.0;
                pintor.line_segment([Pos2::new(x, linea), Pos2::new(x + ancho, linea)], trazo);
            }
            if estilo.tiene(atributo::TACHADO) {
                let linea = y + alto_celda / 2.0;
                pintor.line_segment([Pos2::new(x, linea), Pos2::new(x + ancho, linea)], trazo);
            }
        }
    }

    for r in &estado.resaltados {
        if r.fila < filas && r.columna < columnas {
            let ancho = r.largo.min(columnas - r.columna) as f32 * ancho_celda;
            let rect = Rect::from_min_size(
                Pos2::new(
                    origen.x + r.columna as f32 * ancho_celda,
                    origen.y + r.fila as f32 * alto_celda,
                ),
                Vec2::new(ancho, alto_celda),
            );
            // Va encima del texto: un relleno más fuerte lo taparía. La actual lleva borde.
            pintor.rect_filled(rect, 2.0, paleta.advertencia.gamma_multiply(0.3));
            if r.actual {
                let borde = Stroke::new(2.0, paleta.advertencia);
                pintor.rect_stroke(rect, 2.0, borde, egui::StrokeKind::Outside);
            }
        }
    }

    if let Some((enlace, superior)) = &enlace_subrayado
        && columnas > 0
    {
        // Un enlace partido por el ancho se subraya fila por fila.
        let primera = enlace.inicio / columnas;
        let ultima = (enlace.fin - 1) / columnas;
        for f in primera..=ultima {
            let c0 = if f == primera {
                enlace.inicio % columnas
            } else {
                0
            };
            let c1 = if f == ultima {
                (enlace.fin - 1) % columnas + 1
            } else {
                columnas
            };
            let y = origen.y + (superior + f) as f32 * alto_celda + alto_celda - 2.0;
            let x0 = origen.x + c0 as f32 * ancho_celda;
            let x1 = origen.x + c1 as f32 * ancho_celda;
            pintor.line_segment(
                [Pos2::new(x0, y), Pos2::new(x1, y)],
                Stroke::new(1.0, paleta.primario),
            );
        }
    }

    if grilla.hay_seleccion() {
        let velo = paleta.primario.gamma_multiply(0.35);
        for fila in 0..filas {
            let y = origen.y + fila as f32 * alto_celda;
            let mut columna = 0;
            while columna < columnas {
                if !grilla.esta_seleccionada(columna, fila) {
                    columna += 1;
                    continue;
                }
                let inicio = columna;
                while columna < columnas && grilla.esta_seleccionada(columna, fila) {
                    columna += 1;
                }
                let x = origen.x + inicio as f32 * ancho_celda;
                let ancho = (columna - inicio) as f32 * ancho_celda;
                let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(ancho, alto_celda));
                pintor.rect_filled(rect, 0.0, velo);
            }
        }
    }

    let (col_cursor, fila_cursor) = grilla.cursor;
    if grilla.cursor_visible
        && grilla.desplazamiento() == 0
        && col_cursor < columnas
        && let Some(fila_visible) = grilla.fila_visible_del_cursor()
        && fila_visible < filas
    {
        let esquina = Pos2::new(
            origen.x + col_cursor as f32 * ancho_celda,
            origen.y + fila_visible as f32 * alto_celda,
        );
        let rect_cursor = Rect::from_min_size(esquina, Vec2::new(ancho_celda, alto_celda));
        let forma = grilla.forma_cursor_app.unwrap_or(apariencia.cursor_forma);
        let parpadea = grilla.parpadeo_app.unwrap_or(apariencia.cursor_parpadeo);
        // Al escribir, el cursor se queda fijo un momento para no perderlo de vista.
        let inactivo = ui.input(|i| i.time) - estado.actividad;
        let encendido = if parpadea && enfocado {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(MEDIO_PARPADEO));
            inactivo < 2.0 * MEDIO_PARPADEO || (inactivo / MEDIO_PARPADEO) as i64 % 2 == 0
        } else {
            true
        };
        if enfocado && !encendido {
            // Fase apagada del parpadeo: no se dibuja nada.
        } else if enfocado {
            let relleno = match forma {
                FormaCursor::Bloque => rect_cursor,
                FormaCursor::Subrayado => Rect::from_min_max(
                    Pos2::new(rect_cursor.min.x, rect_cursor.max.y - 2.0),
                    rect_cursor.max,
                ),
                FormaCursor::Barra => {
                    Rect::from_min_size(rect_cursor.min, Vec2::new(2.0, alto_celda))
                }
            };
            pintor.rect_filled(relleno, 0.0, paleta.primario);
        } else {
            // Sin foco, el cursor es solo un contorno.
            pintor.rect_stroke(
                rect_cursor.shrink(0.5),
                0.0,
                Stroke::new(1.0, paleta.primario),
                egui::StrokeKind::Inside,
            );
        }
        let caracter = grilla.celda(col_cursor, fila_cursor).caracter;
        if enfocado && encendido && forma == FormaCursor::Bloque && caracter != ' ' {
            pintor.text(
                esquina,
                Align2::LEFT_TOP,
                caracter,
                fuente,
                paleta.primario_contraste,
            );
        }
    }

    dibujar_barra(&pintor, area, grilla, paleta);
    if columnas > 0 && filas > 0 {
        let g = Geometria {
            area,
            origen,
            ancho_celda,
            alto_celda,
            columnas,
            filas,
        };
        bloques::dibujar(ui, &pintor, grilla, paleta, &g, estado);
    }
    dimensiones
}

/// Enlace bajo el puntero cuando se mantiene Ctrl, ya comprobado, con su fila.
fn enlace_bajo_el_puntero(
    ui: &egui::Ui,
    grilla: &Grilla,
    g: &Geometria,
) -> Option<(Enlace, Destino, usize)> {
    let (ctrl_solo, puntero) = ui.input(|i| {
        let m = i.modifiers;
        (m.ctrl && !m.shift && !m.alt, i.pointer.hover_pos())
    });
    let puntero = puntero.filter(|p| ctrl_solo && g.area.contains(*p))?;
    let (columna, fila) = g.celda_en(puntero);
    let envuelta = |f: usize| {
        grilla
            .celda_visible(g.columnas - 1, f)
            .estilo
            .tiene(atributo::ENVUELTA)
    };
    // Un enlace partido por el ancho ocupa varias filas seguidas: se buscan como una sola.
    let mut superior = fila;
    while superior > 0 && envuelta(superior - 1) {
        superior -= 1;
    }
    let mut inferior = fila;
    while inferior + 1 < g.filas && envuelta(inferior) {
        inferior += 1;
    }
    let cuantas = (inferior - superior + 1) * g.columnas;
    let mut celdas: Vec<char> = Vec::with_capacity(cuantas);
    let mut ids: Vec<u16> = Vec::with_capacity(cuantas);
    for f in superior..=inferior {
        let visibles = grilla.fila_visible(f);
        celdas.extend(visibles.iter().map(|c| c.caracter).take(g.columnas));
        ids.extend(visibles.iter().map(|c| c.estilo.enlace).take(g.columnas));
        celdas.resize((f + 1 - superior) * g.columnas, ' ');
        ids.resize(celdas.len(), 0);
    }
    let posicion = (fila - superior) * g.columnas + columna;
    // Un hipervínculo declarado por el programa (OSC 8) manda sobre lo que parezca texto enlazable.
    let id = ids[posicion];
    let enlace = if id != 0 {
        let inicio = ids[..posicion]
            .iter()
            .rposition(|i| *i != id)
            .map_or(0, |p| p + 1);
        let fin = ids[posicion..]
            .iter()
            .position(|i| *i != id)
            .map_or(ids.len(), |p| posicion + p);
        let direccion = grilla.direccion_de_enlace(id)?;
        let objetivo = objetivo_de_direccion(direccion)?;
        Enlace {
            inicio,
            fin,
            objetivo,
        }
    } else {
        enlaces::buscar(&celdas, posicion)?
    };
    let destino = enlaces::resolver(&enlace.objetivo, &grilla.directorio)?;
    Some((enlace, destino, superior))
}

/// Qué hacer con la dirección de un hipervínculo: solo se abren web, correo y archivos locales;
/// cualquier otro esquema podría lanzar programas registrados en el sistema.
fn objetivo_de_direccion(direccion: &str) -> Option<enlaces::Objetivo> {
    let minuscula = direccion.to_lowercase();
    if minuscula.starts_with("http://")
        || minuscula.starts_with("https://")
        || minuscula.starts_with("mailto:")
    {
        return Some(enlaces::Objetivo::Url(direccion.to_owned()));
    }
    let ruta = crate::terminal::parser::ruta_de_url(direccion)?;
    Some(enlaces::Objetivo::Ruta {
        texto: ruta,
        linea: None,
        columna: None,
    })
}

/// Medidas del área dibujada, necesarias para traducir el ratón a celdas.
pub(super) struct Geometria {
    pub area: Rect,
    pub origen: Pos2,
    pub ancho_celda: f32,
    pub alto_celda: f32,
    pub columnas: usize,
    pub filas: usize,
}

impl Geometria {
    /// Celda bajo una posición de la pantalla, limitada al área visible.
    fn celda_en(&self, posicion: Pos2) -> (usize, usize) {
        let columna = ((posicion.x - self.origen.x) / self.ancho_celda)
            .floor()
            .max(0.0) as usize;
        let fila = ((posicion.y - self.origen.y) / self.alto_celda)
            .floor()
            .max(0.0) as usize;
        (columna.min(self.columnas - 1), fila.min(self.filas - 1))
    }
}

fn teclas_de(m: egui::Modifiers) -> Teclas {
    Teclas {
        mayus: m.shift,
        alt: m.alt,
        ctrl: m.ctrl,
    }
}

/// Rueda del ratón: manda eventos al programa si los pidió; en la pantalla alterna
/// sin ratón mueve el cursor (como `less`); en la pantalla normal recorre el historial.
fn manejar_rueda(ui: &egui::Ui, grilla: &mut Grilla, g: &Geometria, estado: &mut EstadoVista) {
    if !ui.rect_contains_pointer(g.area) {
        return;
    }
    // Ctrl y la rueda cambian el tamaño de la fuente en lugar de recorrer el historial.
    let zoom = ui.input(|i| i.zoom_delta());
    if zoom != 1.0 {
        estado.resto_zoom += zoom.ln();
        let pasos = (estado.resto_zoom / 0.2).trunc();
        estado.resto_zoom -= pasos * 0.2;
        estado.zoom += pasos as i32;
        return;
    }
    // Las fracciones de línea se acumulan para que el scroll lento del trackpad funcione.
    estado.resto_rueda += ui.input(|i| i.smooth_scroll_delta.y) / g.alto_celda;
    let lineas = estado.resto_rueda.trunc();
    estado.resto_rueda -= lineas;
    let lineas = lineas as isize;
    if lineas == 0 {
        return;
    }

    let modificadores = ui.input(|i| i.modifiers);
    let hacia_arriba = lineas > 0;
    if grilla.modo_raton != ModoRaton::Ninguno && !modificadores.shift {
        let posicion = ui.input(|i| i.pointer.hover_pos()).unwrap_or(g.area.min);
        let (columna, fila) = g.celda_en(posicion);
        let evento = EventoRaton {
            boton: if hacia_arriba {
                Boton::RuedaArriba
            } else {
                Boton::RuedaAbajo
            },
            accion: Accion::Pulsar,
            columna,
            fila,
            teclas: teclas_de(modificadores),
        };
        if let Some(bytes) = raton::codificar(&evento, grilla.raton_sgr) {
            for _ in 0..lineas.unsigned_abs() {
                estado.salida.extend_from_slice(&bytes);
            }
        }
    } else if grilla.en_alterna() {
        let prefijo = if grilla.teclas_cursor_aplicacion {
            "\x1bO"
        } else {
            "\x1b["
        };
        let tecla = if hacia_arriba { 'A' } else { 'B' };
        for _ in 0..lineas.unsigned_abs() {
            estado
                .salida
                .extend_from_slice(format!("{prefijo}{tecla}").as_bytes());
        }
    } else {
        grilla.desplazar_vista(lineas);
    }
}

fn boton_de(boton: PointerButton) -> Option<Boton> {
    match boton {
        PointerButton::Primary => Some(Boton::Izquierdo),
        PointerButton::Middle => Some(Boton::Medio),
        PointerButton::Secondary => Some(Boton::Derecho),
        _ => None,
    }
}

/// Envía al programa los clics y movimientos del ratón según el modo que pidió.
fn reportar_raton(ui: &egui::Ui, grilla: &Grilla, g: &Geometria, estado: &mut EstadoVista) {
    let modo = grilla.modo_raton;
    // Falso si hay un menú o un diálogo encima: sus clics no son para el programa.
    let a_la_vista = ui.rect_contains_pointer(g.area);
    let eventos = ui.input(|i| i.events.clone());
    for evento in eventos {
        let (boton, accion, posicion, modificadores) = match evento {
            egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } => {
                let Some(boton) = boton_de(button) else {
                    continue;
                };
                if pressed {
                    if !a_la_vista || !g.area.contains(pos) {
                        continue;
                    }
                    estado.boton = Some(boton);
                    (boton, Accion::Pulsar, pos, modifiers)
                } else if estado.boton.take().is_some() {
                    (boton, Accion::Soltar, pos, modifiers)
                } else {
                    continue;
                }
            }
            egui::Event::PointerMoved(pos) if g.area.contains(pos) => {
                let boton = match estado.boton {
                    Some(b) if modo >= ModoRaton::Arrastre => b,
                    None if modo == ModoRaton::Movimiento && a_la_vista => Boton::Ninguno,
                    _ => continue,
                };
                (boton, Accion::Mover, pos, ui.input(|i| i.modifiers))
            }
            _ => continue,
        };

        let (columna, fila) = g.celda_en(posicion);
        // El movimiento solo se informa al cambiar de celda.
        if accion == Accion::Mover && estado.ultima_celda == Some((columna, fila)) {
            continue;
        }
        estado.ultima_celda = Some((columna, fila));
        let evento = EventoRaton {
            boton,
            accion,
            columna,
            fila,
            teclas: teclas_de(modificadores),
        };
        if let Some(bytes) = raton::codificar(&evento, grilla.raton_sgr) {
            estado.salida.extend_from_slice(&bytes);
        }
    }
}

/// Selección con el ratón: arrastrar, doble clic (palabra), triple clic (línea)
/// y clic simple para quitarla. Arrastrar fuera del área desplaza el historial.
fn manejar_raton(ui: &egui::Ui, respuesta: &egui::Response, grilla: &mut Grilla, g: &Geometria) {
    let celda_en = |posicion: Pos2| g.celda_en(posicion);
    let Some(posicion) = respuesta.interact_pointer_pos() else {
        return;
    };
    let arrastrando = respuesta.dragged_by(PointerButton::Primary);
    if arrastrando {
        if posicion.y < g.area.min.y {
            grilla.desplazar_vista(1);
            ui.ctx().request_repaint();
        } else if posicion.y > g.area.max.y {
            grilla.desplazar_vista(-1);
            ui.ctx().request_repaint();
        }
    }
    let (columna, fila) = celda_en(posicion);
    if respuesta.triple_clicked() {
        grilla.seleccionar_linea(fila);
    } else if respuesta.double_clicked() {
        grilla.seleccionar_palabra(columna, fila);
    } else if respuesta.drag_started_by(PointerButton::Primary) {
        // La selección empieza donde se pulsó, no donde ya se movió el puntero.
        let inicio = ui.input(|i| i.pointer.press_origin()).unwrap_or(posicion);
        let (c0, f0) = celda_en(inicio);
        grilla.iniciar_seleccion(c0, f0);
        grilla.extender_seleccion(columna, fila);
    } else if arrastrando {
        grilla.extender_seleccion(columna, fila);
    } else if respuesta.clicked() {
        grilla.limpiar_seleccion();
    }
}

/// Indicador de posición dentro del historial, visible solo si hay historial.
fn dibujar_barra(pintor: &egui::Painter, area: Rect, grilla: &Grilla, paleta: &Paleta) {
    let historial = grilla.max_desplazamiento();
    if historial == 0 || grilla.en_alterna() {
        return;
    }
    let total = (historial + grilla.filas) as f32;
    let alto_pista = area.height() - MARGEN_BARRA;
    let alto_barra = (alto_pista * grilla.filas as f32 / total).max(24.0);
    // 0 = arriba del todo; el desplazamiento 0 (pantalla en vivo) es abajo del todo.
    let avance = 1.0 - grilla.desplazamiento() as f32 / historial as f32;
    let y = area.min.y + MARGEN_BARRA / 2.0 + (alto_pista - alto_barra) * avance;
    let barra = Rect::from_min_size(Pos2::new(area.max.x - 10.0, y), Vec2::new(6.0, alto_barra));
    pintor.rect_filled(barra, 3.0, paleta.borde);
}

/// Estado del dibujo que persiste entre cuadros.
#[derive(Default)]
pub struct EstadoVista {
    resto_rueda: f32,
    /// Botón pulsado mientras el programa recibe eventos de ratón.
    boton: Option<Boton>,
    ultima_celda: Option<(usize, usize)>,
    /// Bytes que la vista quiere enviar al shell (ratón y rueda); la aplicación los recoge.
    pub salida: Vec<u8>,
    /// Pasos de zoom pedidos con Ctrl y la rueda; la aplicación los recoge.
    pub zoom: i32,
    /// Instante (segundos de egui) de la última tecla enviada; fija el cursor al escribir.
    pub actividad: f64,
    /// Enlace que el usuario abrió con Ctrl+clic; la aplicación lo recoge.
    pub abrir: Option<Destino>,
    /// Clic derecho sobre la terminal: copia la selección o, si no hay, pega.
    pub clic_derecho: bool,
    resto_zoom: f32,
    /// Coincidencias de la búsqueda que se ven ahora; las pone la aplicación en cada cuadro.
    pub resaltados: Vec<Resaltado>,
}
