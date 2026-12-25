//! Lo que se dibuja junto a cada comando: su resultado en el margen, cuánto tardó y los botones para
//! plegar su salida, copiarla o repetirlo.

use std::time::Duration;

use eframe::egui::{self, Align2, FontId, Pos2, Rect, Vec2, vec2};
use egui_phosphor::regular as iconos;

use super::tema::Paleta;
use super::vista_terminal::{EstadoVista, Geometria, se_lee};
use crate::terminal::grilla::{Bloque, Grilla, ModoRaton};

/// Lo que tarda un comando para que se muestre sin acercar el puntero.
const NOTABLE: Duration = Duration::from_secs(1);

/// `4.2 s`, `3 min 5 s` o `1 h 2 min`.
pub fn texto_de_duracion(duracion: Duration) -> String {
    let segundos = duracion.as_secs();
    match segundos {
        0 => format!("{} ms", duracion.as_millis()),
        1..60 => format!("{:.1} s", duracion.as_secs_f32().min(59.9)),
        60..3600 => format!("{} min {} s", segundos / 60, segundos % 60),
        _ => format!("{} h {} min", segundos / 3600, segundos / 60 % 60),
    }
}

fn texto_de_lineas(lineas: usize) -> String {
    match lineas {
        1 => "1 línea".to_owned(),
        n => format!("{n} líneas"),
    }
}

pub(super) fn dibujar(
    ui: &egui::Ui,
    pintor: &egui::Painter,
    grilla: &mut Grilla,
    paleta: &Paleta,
    g: &Geometria,
    estado: &mut EstadoVista,
) {
    let bloques = grilla.bloques_visibles();
    let bloques = bloques.iter().filter(|b| b.fila < g.filas);
    let puntero = ui.input(|i| i.pointer.hover_pos());
    let puntero = puntero.filter(|_| ui.rect_contains_pointer(g.area));
    let mut pedido = None;
    for bloque in bloques {
        let y = g.origen.y + bloque.fila as f32 * g.alto_celda;
        let fila = Rect::from_min_max(
            Pos2::new(g.area.min.x, y),
            Pos2::new(g.area.max.x, y + g.alto_celda),
        );
        dibujar_resultado(pintor, fila, bloque, paleta, g);
        // Con el ratón en manos del programa, los clics son suyos.
        let encima = grilla.modo_raton == ModoRaton::Ninguno
            && puntero.is_some_and(|p| fila.contains(p))
            && !ui.input(|i| i.pointer.any_down() && i.pointer.is_decidedly_dragging());
        if encima {
            pedido = botones(ui, pintor, grilla, fila, bloque, paleta).or(pedido);
        } else {
            dibujar_resumen(pintor, grilla, fila, bloque, paleta, g);
        }
    }
    match pedido {
        Some(Pedido::Plegar(indice)) => {
            grilla.alternar_pliegue(indice);
        }
        Some(Pedido::Copiar(indice)) => {
            if grilla.seleccionar_salida(indice)
                && let Some(texto) = grilla.texto_seleccionado()
            {
                ui.ctx().copy_text(texto);
            }
        }
        // Se escribe sin Intro: el texto sale de la pantalla, donde un programa pudo falsearlo.
        Some(Pedido::Repetir(comando)) => {
            grilla.ir_al_final();
            estado.salida.extend(comando.into_bytes());
        }
        None => {}
    }
}

/// Barrita en el margen: verde si el comando salió bien, roja si falló y gris si no se sabe.
fn dibujar_resultado(
    pintor: &egui::Painter,
    fila: Rect,
    bloque: &Bloque,
    paleta: &Paleta,
    g: &Geometria,
) {
    if g.origen.x - g.area.min.x < 6.0 {
        return;
    }
    let color = match bloque.codigo {
        Some(0) => paleta.exito,
        Some(_) => paleta.peligro,
        None => paleta.texto_tenue,
    };
    let barra = Rect::from_min_size(
        fila.min + vec2(2.0, 2.0),
        Vec2::new(3.0, (g.alto_celda - 4.0).max(2.0)),
    );
    pintor.rect_filled(barra, 1.5, color);
}

/// A la derecha de la fila: cuánto tardó, si fue notable, y las líneas que oculta.
fn dibujar_resumen(
    pintor: &egui::Painter,
    grilla: &Grilla,
    fila: Rect,
    bloque: &Bloque,
    paleta: &Paleta,
    g: &Geometria,
) {
    let duracion = bloque.duracion.filter(|d| *d >= NOTABLE);
    let mut partes = Vec::new();
    if let Some(lineas) = bloque.plegadas {
        partes.push(format!(
            "{} {}",
            iconos::CARET_RIGHT,
            texto_de_lineas(lineas)
        ));
    }
    partes.extend(duracion.map(texto_de_duracion));
    if partes.is_empty() {
        return;
    }
    let galeria = pintor.layout_no_wrap(
        partes.join("  ·  "),
        FontId::proportional(12.0),
        paleta.texto_tenue,
    );
    let derecha = fila.max.x - 16.0;
    let izquierda = derecha - galeria.size().x;
    // La duración no tapa texto; lo plegado se avisa siempre.
    let primera = ((izquierda - g.origen.x) / g.ancho_celda).floor().max(0.0) as usize;
    let celdas = grilla.fila_visible(bloque.fila);
    let libre = celdas.iter().skip(primera).all(|c| c.caracter == ' ');
    if !libre && bloque.plegadas.is_none() {
        return;
    }
    let lugar = Pos2::new(izquierda, fila.center().y - galeria.size().y / 2.0);
    if !libre {
        let fondo = Rect::from_min_size(lugar, galeria.size()).expand(4.0);
        pintor.rect_filled(fondo, 4.0, paleta.superficie_2);
    }
    pintor.galley(lugar, galeria, paleta.texto_tenue);
}

enum Pedido {
    Plegar(usize),
    Copiar(usize),
    Repetir(String),
}

/// Con el puntero sobre el comando: sus botones, de derecha a izquierda, y cuánto tardó.
fn botones(
    ui: &egui::Ui,
    pintor: &egui::Painter,
    grilla: &Grilla,
    fila: Rect,
    bloque: &Bloque,
    paleta: &Paleta,
) -> Option<Pedido> {
    let indice = bloque.indice;
    let con_salida = grilla.tiene_salida(indice);
    // Con partes que no se ven no se ofrece: el usuario no sabría qué está repitiendo.
    let comando = grilla
        .celdas_de_comando(indice)
        .filter(|celdas| {
            let mut visibles = celdas.iter().filter(|c| c.caracter != ' ');
            visibles.all(|c| se_lee(c.estilo, paleta))
        })
        .map(|celdas| celdas.iter().map(|c| c.caracter).collect::<String>());
    let terminado = indice + 1 < grilla.marcas.len();
    let mut lista = Vec::new();
    if terminado && let Some(comando) = comando {
        let puede = grilla.prompt_vacio();
        let ayuda = if puede {
            format!("Escribir de nuevo, sin ejecutar:\n{comando}")
        } else {
            "Para repetirlo, el prompt debe estar vacío".to_owned()
        };
        let pedido = puede.then_some(Pedido::Repetir(comando));
        lista.push((iconos::ARROW_CLOCKWISE, ayuda, pedido));
    }
    if con_salida {
        lista.push((
            iconos::COPY,
            "Copiar la salida".to_owned(),
            Some(Pedido::Copiar(indice)),
        ));
    }
    if grilla.se_puede_plegar(indice) {
        let (icono, ayuda) = match bloque.plegadas {
            Some(_) => (iconos::CARET_RIGHT, "Mostrar la salida"),
            None => (iconos::CARET_DOWN, "Plegar la salida"),
        };
        lista.push((icono, ayuda.to_owned(), Some(Pedido::Plegar(indice))));
    }
    let detalle: Vec<String> = [
        bloque.plegadas.map(texto_de_lineas),
        bloque.duracion.map(texto_de_duracion),
        bloque
            .codigo
            .filter(|c| *c != 0)
            .map(|c| format!("error {c}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    if lista.is_empty() && detalle.is_empty() {
        return None;
    }

    let lado = fila.height().clamp(16.0, 24.0);
    let galeria = pintor.layout_no_wrap(
        detalle.join("  ·  "),
        FontId::proportional(12.0),
        paleta.texto_tenue,
    );
    let ancho = lista.len() as f32 * lado + galeria.size().x + 16.0;
    let fondo = Rect::from_min_max(
        Pos2::new(fila.max.x - 14.0 - ancho, fila.min.y),
        Pos2::new(fila.max.x - 14.0, fila.max.y),
    );
    pintor.rect_filled(fondo, 4.0, paleta.superficie_2);
    let texto = Pos2::new(fondo.min.x + 8.0, fila.center().y - galeria.size().y / 2.0);
    pintor.galley(texto, galeria, paleta.texto_tenue);

    let mut elegido = None;
    for (n, (icono, ayuda, pedido)) in lista.into_iter().enumerate() {
        let centro = Pos2::new(fondo.max.x - 4.0 - (n as f32 + 0.5) * lado, fila.center().y);
        let respuesta = ui
            .interact(
                Rect::from_center_size(centro, vec2(lado, fila.height())),
                ui.scope_id().with(("bloque", indice, icono)),
                if pedido.is_some() {
                    egui::Sense::CLICK
                } else {
                    egui::Sense::hover()
                },
            )
            .on_hover_text(ayuda);
        let color = match (&pedido, respuesta.hovered()) {
            (None, _) => paleta.borde,
            (Some(_), true) => paleta.primario,
            (Some(_), false) => paleta.texto,
        };
        pintor.text(
            centro,
            Align2::CENTER_CENTER,
            icono,
            FontId::proportional(14.0),
            color,
        );
        if respuesta.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
        }
        if respuesta.clicked() {
            elegido = pedido;
        }
    }
    elegido
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_duracion_se_escribe_segun_su_tamano() {
        let texto = |ms| texto_de_duracion(Duration::from_millis(ms));
        assert_eq!(texto(340), "340 ms");
        assert_eq!(texto(4_240), "4.2 s");
        assert_eq!(texto(59_990), "59.9 s");
        assert_eq!(texto(185_000), "3 min 5 s");
        assert_eq!(texto(3_725_000), "1 h 2 min");
    }

    #[test]
    fn un_texto_del_color_del_fondo_no_se_lee() {
        use crate::interfaz::tema::PALETA_OSCURA;
        use crate::terminal::grilla::{Color, Estilo, atributo};
        let con = |primer_plano, atributos| Estilo {
            primer_plano,
            atributos,
            ..Default::default()
        };
        let se_lee = |estilo| se_lee(estilo, &PALETA_OSCURA);
        let fondo = PALETA_OSCURA.fondo;
        let igual_al_fondo = Color::Rgb(fondo.r(), fondo.g(), fondo.b());
        assert!(se_lee(con(Color::Predeterminado, 0)));
        assert!(se_lee(con(Color::Predeterminado, atributo::TENUE)));
        assert!(!se_lee(con(igual_al_fondo, 0)));
    }
}
