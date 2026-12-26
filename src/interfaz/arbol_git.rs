//! Árbol de commits del panel lateral: reparto de las ramas en columnas y su dibujo.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;

use super::git::{Commit, Referencia};
use super::tema::{self, Paleta};

/// Separación entre columnas y columnas que se dibujan; las demás se juntan en la última.
const PASO: f32 = 14.0;
const MAX_COLUMNAS: usize = 7;
pub const ALTO_DE_FILA: f32 = 42.0;

/// Tramo de línea entre dos columnas, y el color de su rama.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tramo {
    desde: usize,
    hasta: usize,
    color: usize,
}

/// Lo que se dibuja junto a un commit: su punto y las líneas que llegan a él, salen o pasan.
#[derive(Default, PartialEq, Debug)]
pub struct Fila {
    columna: usize,
    color: usize,
    arriba: Vec<Tramo>,
    abajo: Vec<Tramo>,
}

/// Reparte los commits, del más nuevo al más antiguo, en columnas.
pub fn repartir(commits: &[Commit]) -> Vec<Fila> {
    // Cada columna espera al commit que la continúa.
    let mut columnas: Vec<Option<(&str, usize)>> = Vec::new();
    let mut mostrados = HashSet::new();
    let mut siguiente_color = 0;
    let mut filas = Vec::with_capacity(commits.len());
    fn libre<T>(columnas: &mut Vec<Option<T>>) -> usize {
        columnas
            .iter()
            .position(Option::is_none)
            .unwrap_or_else(|| {
                columnas.push(None);
                columnas.len() - 1
            })
    }
    for commit in commits {
        let espera = |c: &Option<(&str, usize)>| c.is_some_and(|(h, _)| h == commit.hash);
        let (columna, color) = match columnas.iter().position(espera) {
            Some(i) => (i, columnas[i].map_or(0, |(_, color)| color)),
            None => {
                siguiente_color += 1;
                (libre(&mut columnas), siguiente_color - 1)
            }
        };
        let mut fila = Fila {
            columna,
            color,
            ..Fila::default()
        };
        for (i, ocupada) in columnas.iter_mut().enumerate() {
            let Some((hash, color)) = *ocupada else {
                continue;
            };
            let llega = hash == commit.hash;
            fila.arriba.push(Tramo {
                desde: i,
                hasta: if llega { columna } else { i },
                color,
            });
            if llega {
                *ocupada = None;
            } else {
                fila.abajo.push(Tramo {
                    desde: i,
                    hasta: i,
                    color,
                });
            }
        }
        mostrados.insert(commit.hash.as_str());
        for (n, padre) in commit.padres.iter().enumerate() {
            // Con relojes desajustados un padre puede salir antes que su hijo.
            if mostrados.contains(padre.as_str()) {
                continue;
            }
            // El primer padre sigue en la misma columna aunque otra ya lo espere: se juntan al
            // llegar a él, y así la rama principal queda recta.
            let (hasta, color) = if n == 0 {
                if columna >= columnas.len() {
                    columnas.resize(columna + 1, None);
                }
                columnas[columna] = Some((padre, color));
                (columna, color)
            } else if let Some((i, color)) = columnas.iter().enumerate().find_map(|(i, c)| {
                c.filter(|(hash, _)| hash == padre)
                    .map(|(_, color)| (i, color))
            }) {
                (i, color)
            } else {
                let i = libre(&mut columnas);
                columnas[i] = Some((padre, siguiente_color));
                siguiente_color += 1;
                (i, siguiente_color - 1)
            };
            fila.abajo.push(Tramo {
                desde: columna,
                hasta,
                color,
            });
        }
        while columnas.last().is_some_and(Option::is_none) {
            columnas.pop();
        }
        filas.push(fila);
    }
    filas
}

fn color_de_rama(paleta: &Paleta, n: usize) -> egui::Color32 {
    // Sin verde, ámbar ni rojo: parecería que la rama está bien o mal.
    let ansi = |n: usize| paleta.ansi16.map_or(paleta.info, |tabla| tabla[n]);
    let colores = [paleta.primario, ansi(5), ansi(6), paleta.texto_tenue];
    colores[n % colores.len()]
}

/// Tiempo transcurrido, en corto: `6 min`, `3 h`, `2 d`.
pub fn hace(segundos: u64) -> String {
    let (cantidad, unidad) = match segundos {
        0..60 => return "ahora".to_owned(),
        60..3600 => (segundos / 60, "min"),
        3600..86_400 => (segundos / 3600, "h"),
        86_400..2_592_000 => (segundos / 86_400, "d"),
        2_592_000..31_536_000 => match segundos / 2_592_000 {
            1 => (1, "mes"),
            n => (n, "meses"),
        },
        _ => match segundos / 31_536_000 {
            1 => (1, "año"),
            n => (n, "años"),
        },
    };
    format!("{cantidad} {unidad}")
}

pub fn hace_desde(fecha: u64) -> String {
    let ahora = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    hace(ahora.saturating_sub(fecha))
}

/// Texto de una línea que termina en «…» si no cabe en `ancho`.
pub fn recortado(
    ui: &egui::Ui,
    texto: &str,
    tam: f32,
    color: egui::Color32,
    ancho: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut trabajo =
        egui::text::LayoutJob::simple_singleline(texto.to_owned(), tema::letra(ui, tam), color);
    trabajo.wrap = egui::text::TextWrapping::truncate_at_width(ancho.max(0.0));
    ui.painter().layout_job(trabajo)
}

/// Ancho que ocupan las columnas del árbol.
pub fn ancho_del_arbol(filas: &[Fila]) -> f32 {
    let usadas = filas
        .iter()
        .flat_map(|f| f.arriba.iter().chain(&f.abajo))
        .map(|t| t.desde.max(t.hasta) + 1)
        .max()
        .unwrap_or(1)
        .min(MAX_COLUMNAS);
    usadas as f32 * PASO + 6.0
}

fn x_de(izquierda: f32, columna: usize) -> f32 {
    izquierda + 8.0 + columna.min(MAX_COLUMNAS - 1) as f32 * PASO
}

/// Dibuja un commit y devuelve su respuesta. `abierto` lo resalta.
pub fn fila(
    ui: &mut egui::Ui,
    paleta: &Paleta,
    commit: &Commit,
    fila: &Fila,
    ancho_arbol: f32,
    abierto: bool,
) -> egui::Response {
    let f = tema::escala(ui);
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), ALTO_DE_FILA * f),
        egui::Sense::click(),
    );
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let pintor = ui.painter_at(rect);
    if abierto || resp.hovered() {
        let fondo = egui::Rect::from_min_max(
            egui::pos2(rect.min.x + ancho_arbol, rect.min.y + 1.0),
            rect.max - egui::vec2(0.0, 1.0),
        );
        pintor.rect_filled(fondo, 4.0, paleta.superficie_2);
    }
    tema::marcar_foco(ui, &resp);
    let centro = egui::pos2(x_de(rect.min.x, fila.columna), rect.min.y + 13.0 * f);
    for (tramos, y0, y1) in [
        (&fila.arriba, rect.min.y, centro.y),
        (&fila.abajo, centro.y, rect.max.y),
    ] {
        for tramo in tramos {
            let desde = egui::pos2(x_de(rect.min.x, tramo.desde), y0);
            let hasta = egui::pos2(x_de(rect.min.x, tramo.hasta), y1);
            let trazo = egui::Stroke::new(1.5, color_de_rama(paleta, tramo.color));
            if desde.x == hasta.x {
                pintor.line_segment([desde, hasta], trazo);
            } else {
                let medio = (y0 + y1) / 2.0;
                pintor.add(egui::epaint::CubicBezierShape::from_points_stroke(
                    [
                        desde,
                        egui::pos2(desde.x, medio),
                        egui::pos2(hasta.x, medio),
                        hasta,
                    ],
                    false,
                    egui::Color32::TRANSPARENT,
                    trazo,
                ));
            }
        }
    }
    let actual = commit
        .referencias
        .iter()
        .any(|r| matches!(r, Referencia::Actual(_)));
    let color = color_de_rama(paleta, fila.color);
    pintor.circle_filled(centro, 4.5, color);
    if !actual {
        pintor.circle_filled(centro, 2.5, paleta.superficie);
    }

    let izquierda = rect.min.x + ancho_arbol + 8.0;
    let derecha = rect.max.x - 8.0;
    let tiempo = recortado(
        ui,
        &hace_desde(commit.fecha),
        11.0,
        paleta.texto_tenue,
        80.0,
    );
    let ancho_tiempo = tiempo.size().x;
    pintor.galley(
        egui::pos2(derecha - ancho_tiempo, rect.min.y + 24.0 * f),
        tiempo,
        paleta.texto_tenue,
    );
    let asunto = recortado(ui, &commit.asunto, 13.0, paleta.texto, derecha - izquierda);
    pintor.galley(
        egui::pos2(izquierda, rect.min.y + 5.0 * f),
        asunto,
        paleta.texto,
    );

    let y = rect.min.y + 23.0 * f;
    let hash = recortado(ui, &commit.corto, 11.0, paleta.texto_tenue, 80.0);
    let mut x = izquierda + hash.size().x + 6.0;
    pintor.galley(egui::pos2(izquierda, y + 1.0), hash, paleta.texto_tenue);
    for referencia in &commit.referencias {
        let (nombre, color) = match referencia {
            Referencia::Actual(n) => (n, paleta.primario),
            Referencia::Local(n) => (n, paleta.exito),
            Referencia::Remota(n) => (n, paleta.texto_tenue),
            Referencia::Etiqueta(n) => (n, paleta.advertencia),
        };
        let libre = derecha - ancho_tiempo - 8.0 - x - 10.0;
        if libre < 24.0 {
            break;
        }
        let texto = recortado(ui, nombre, 11.0, color, libre.min(140.0));
        let marco = egui::Rect::from_min_size(
            egui::pos2(x, y),
            egui::vec2(texto.size().x + 10.0, 15.0 * f),
        );
        pintor.rect_stroke(
            marco,
            4.0,
            egui::Stroke::new(1.0, color.gamma_multiply(0.6)),
            egui::StrokeKind::Inside,
        );
        pintor.galley(egui::pos2(x + 5.0, y + 1.0), texto, color);
        x = marco.max.x + 4.0;
    }
    resp
}

/// Continúa las líneas del árbol junto al detalle desplegado de un commit.
pub fn continuar(ui: &egui::Ui, paleta: &Paleta, fila: &Fila, zona: egui::Rect) {
    for tramo in &fila.abajo {
        ui.painter().vline(
            x_de(zona.min.x, tramo.hasta),
            zona.y_range(),
            egui::Stroke::new(1.5, color_de_rama(paleta, tramo.color)),
        );
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn commit(hash: &str, padres: &[&str]) -> Commit {
        Commit {
            hash: hash.to_owned(),
            corto: hash.to_owned(),
            padres: padres.iter().map(|p| (*p).to_owned()).collect(),
            referencias: Vec::new(),
            fecha: 0,
            asunto: String::new(),
        }
    }

    #[test]
    fn una_rama_se_abre_y_se_vuelve_a_unir() {
        // u une r (rama) con m; ambas nacen de b.
        let filas = repartir(&[
            commit("u", &["m", "r"]),
            commit("r", &["b"]),
            commit("m", &["b"]),
            commit("b", &["a"]),
            commit("a", &[]),
        ]);
        let columnas: Vec<usize> = filas.iter().map(|f| f.columna).collect();
        assert_eq!(columnas, [0, 1, 0, 0, 0]);
        let extremos = |t: &[Tramo]| t.iter().map(|t| (t.desde, t.hasta)).collect::<Vec<_>>();
        assert_eq!(extremos(&filas[0].abajo), [(0, 0), (0, 1)]);
        // Las dos columnas esperan a `b` y se juntan en él.
        assert_eq!(extremos(&filas[2].abajo), [(1, 1), (0, 0)]);
        assert_eq!(extremos(&filas[3].arriba), [(0, 0), (1, 0)]);
        assert!(filas[4].abajo.is_empty());
    }

    #[test]
    fn un_padre_ya_mostrado_no_deja_una_linea_sin_fin() {
        let filas = repartir(&[commit("p", &[]), commit("h", &["p"])]);
        assert!(filas[1].abajo.is_empty());
    }

    #[test]
    fn el_tiempo_se_dice_en_corto() {
        let casos = [
            (5, "ahora"),
            (360, "6 min"),
            (7200, "2 h"),
            (2_600_000, "1 mes"),
        ];
        for (segundos, texto) in casos {
            assert_eq!(hace(segundos), texto);
        }
    }
}
