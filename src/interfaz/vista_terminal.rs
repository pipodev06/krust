//! Dibujo de la grilla de la terminal con fuente monoespaciada.

use eframe::egui::{self, Align2, FontId, Pos2, Rect, Sense, Vec2};

use super::tema::Paleta;
use crate::terminal::grilla::{ColorCelda, Grilla};

/// Margen interior alrededor del texto (escala de 4 px).
const MARGEN: f32 = 16.0;
/// Interlineado respecto del tamaño de fuente.
const INTERLINEADO: f32 = 1.4;

/// Columnas y filas que caben en el área dibujada.
pub struct Dimensiones {
    pub columnas: usize,
    pub filas: usize,
}

fn color_de(celda: ColorCelda, paleta: &Paleta) -> egui::Color32 {
    match celda {
        ColorCelda::Texto => paleta.texto,
        ColorCelda::Tenue => paleta.texto_tenue,
        ColorCelda::Ansi(indice) => paleta.ansi(indice),
    }
}

/// Dibuja la grilla ocupando todo el espacio disponible y devuelve cuántas
/// columnas y filas caben.
pub fn dibujar(
    ui: &mut egui::Ui,
    grilla: &Grilla,
    paleta: &Paleta,
    tamano_fuente: f32,
) -> Dimensiones {
    let fuente = FontId::monospace(tamano_fuente);
    let ancho_celda = ui
        .painter()
        .layout_no_wrap("M".to_owned(), fuente.clone(), paleta.texto)
        .size()
        .x;
    let alto_celda = (tamano_fuente * INTERLINEADO).round();

    let (area, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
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

    for fila in 0..filas {
        let y = origen.y + fila as f32 * alto_celda;
        // Se agrupan celdas contiguas del mismo color para dibujar menos textos.
        let mut columna = 0;
        while columna < columnas {
            let color = grilla.celda(columna, fila).color;
            let inicio = columna;
            let mut tramo = String::new();
            while columna < columnas && grilla.celda(columna, fila).color == color {
                tramo.push(grilla.celda(columna, fila).caracter);
                columna += 1;
            }
            if tramo.trim().is_empty() {
                continue;
            }
            let x = origen.x + inicio as f32 * ancho_celda;
            pintor.text(
                Pos2::new(x, y),
                Align2::LEFT_TOP,
                tramo,
                fuente.clone(),
                color_de(color, paleta),
            );
        }
    }

    let (col_cursor, fila_cursor) = grilla.cursor;
    if col_cursor < columnas && fila_cursor < filas {
        let esquina = Pos2::new(
            origen.x + col_cursor as f32 * ancho_celda,
            origen.y + fila_cursor as f32 * alto_celda,
        );
        pintor.rect_filled(
            Rect::from_min_size(esquina, Vec2::new(ancho_celda, alto_celda)),
            0.0,
            paleta.primario,
        );
    }

    dimensiones
}
