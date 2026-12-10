//! Dibujo de la grilla de la terminal con fuente monoespaciada.

use eframe::egui::{self, Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Stroke, Vec2};

use super::tema::Paleta;
use crate::terminal::grilla::{Color, Estilo, Grilla, atributo};

/// Margen interior alrededor del texto (escala de 4 px).
const MARGEN: f32 = 16.0;
/// Interlineado respecto del tamaño de fuente.
const INTERLINEADO: f32 = 1.4;

/// Columnas y filas que caben en el área dibujada.
pub struct Dimensiones {
    pub columnas: usize,
    pub filas: usize,
}

/// Colores del cubo de 6 × 6 × 6 de la paleta de 256 colores.
const NIVELES_CUBO: [u8; 6] = [0, 95, 135, 175, 215, 255];

fn indexado(indice: u8, paleta: &Paleta) -> Color32 {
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

/// Colores finales de un estilo: (texto, fondo). El fondo es `None` si es el del tema.
fn colores_de(estilo: Estilo, paleta: &Paleta) -> (Color32, Option<Color32>) {
    let texto = resolver(estilo.primer_plano, paleta.texto, paleta);
    let fondo = match estilo.fondo {
        Color::Predeterminado => None,
        otro => Some(resolver(otro, paleta.fondo, paleta)),
    };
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

/// Dibuja la grilla ocupando todo el espacio disponible y devuelve cuántas
/// columnas y filas caben.
pub fn dibujar(
    ui: &mut egui::Ui,
    grilla: &mut Grilla,
    paleta: &Paleta,
    tamano_fuente: f32,
    estado: &mut EstadoVista,
) -> Dimensiones {
    let fuente = FontId::monospace(tamano_fuente);
    let ancho_celda = ui
        .painter()
        .layout_no_wrap("M".to_owned(), fuente.clone(), paleta.texto)
        .size()
        .x;
    let alto_celda = (tamano_fuente * INTERLINEADO).round();

    let (area, respuesta) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    if ui.rect_contains_pointer(area) {
        // Las fracciones de línea se acumulan para que el scroll lento del trackpad funcione.
        estado.resto_rueda += ui.input(|i| i.smooth_scroll_delta.y) / alto_celda;
        let lineas = estado.resto_rueda.trunc();
        estado.resto_rueda -= lineas;
        grilla.desplazar_vista(lineas as isize);
    }
    let pintor = ui.painter_at(area);
    pintor.rect_filled(area, 0.0, paleta.fondo);

    let origen = area.min + Vec2::splat(MARGEN);
    let util = area.size() - Vec2::splat(MARGEN * 2.0);
    let dimensiones = Dimensiones {
        columnas: (util.x / ancho_celda).floor().max(0.0) as usize,
        filas: (util.y / alto_celda).floor().max(0.0) as usize,
    };

    let columnas = dimensiones.columnas.min(grilla.columnas);
    let filas = dimensiones.filas.min(grilla.filas);

    if respuesta.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    if columnas > 0 && filas > 0 {
        manejar_raton(
            ui,
            &respuesta,
            grilla,
            Geometria {
                area,
                origen,
                ancho_celda,
                alto_celda,
                columnas,
                filas,
            },
        );
    }

    for fila in 0..filas {
        let y = origen.y + fila as f32 * alto_celda;
        // Se agrupan celdas contiguas con el mismo estilo para dibujar menos textos.
        let mut columna = 0;
        while columna < columnas {
            let estilo = grilla.celda_visible(columna, fila).estilo;
            let inicio = columna;
            let mut tramo = String::new();
            while columna < columnas && grilla.celda_visible(columna, fila).estilo == estilo {
                tramo.push(grilla.celda_visible(columna, fila).caracter);
                columna += 1;
            }

            let x = origen.x + inicio as f32 * ancho_celda;
            let ancho = (columna - inicio) as f32 * ancho_celda;
            let (color_texto, color_fondo) = colores_de(estilo, paleta);

            if let Some(fondo) = color_fondo {
                let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(ancho, alto_celda));
                pintor.rect_filled(rect, 0.0, fondo);
            }
            if !tramo.trim().is_empty() {
                let posicion = Pos2::new(x, y);
                pintor.text(
                    posicion,
                    Align2::LEFT_TOP,
                    &tramo,
                    fuente.clone(),
                    color_texto,
                );
                if estilo.tiene(atributo::NEGRITA) {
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
        && fila_cursor < filas
    {
        let esquina = Pos2::new(
            origen.x + col_cursor as f32 * ancho_celda,
            origen.y + fila_cursor as f32 * alto_celda,
        );
        pintor.rect_filled(
            Rect::from_min_size(esquina, Vec2::new(ancho_celda, alto_celda)),
            0.0,
            paleta.primario,
        );
        let caracter = grilla.celda(col_cursor, fila_cursor).caracter;
        if caracter != ' ' {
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
    dimensiones
}

/// Medidas del área dibujada, necesarias para traducir el ratón a celdas.
struct Geometria {
    area: Rect,
    origen: Pos2,
    ancho_celda: f32,
    alto_celda: f32,
    columnas: usize,
    filas: usize,
}

/// Selección con el ratón: arrastrar, doble clic (palabra), triple clic (línea)
/// y clic simple para quitarla. Arrastrar fuera del área desplaza el historial.
fn manejar_raton(ui: &egui::Ui, respuesta: &egui::Response, grilla: &mut Grilla, g: Geometria) {
    let celda_en = |posicion: Pos2| -> (usize, usize) {
        let columna = ((posicion.x - g.origen.x) / g.ancho_celda).floor().max(0.0) as usize;
        let fila = ((posicion.y - g.origen.y) / g.alto_celda).floor().max(0.0) as usize;
        (columna.min(g.columnas - 1), fila.min(g.filas - 1))
    };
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
    let historial = grilla.lineas_historial();
    if historial == 0 {
        return;
    }
    let total = (historial + grilla.filas) as f32;
    let alto_pista = area.height() - MARGEN;
    let alto_barra = (alto_pista * grilla.filas as f32 / total).max(24.0);
    // 0 = arriba del todo; el desplazamiento 0 (pantalla en vivo) es abajo del todo.
    let avance = 1.0 - grilla.desplazamiento() as f32 / historial as f32;
    let y = area.min.y + MARGEN / 2.0 + (alto_pista - alto_barra) * avance;
    let barra = Rect::from_min_size(Pos2::new(area.max.x - 10.0, y), Vec2::new(6.0, alto_barra));
    pintor.rect_filled(barra, 3.0, paleta.borde);
}

/// Estado del dibujo que persiste entre cuadros.
#[derive(Default)]
pub struct EstadoVista {
    resto_rueda: f32,
}
