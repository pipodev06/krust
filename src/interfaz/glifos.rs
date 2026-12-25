//! Símbolos que la fuente no dibuja a la medida de la celda: iconos de las Nerd Font, emojis y las
//! piezas con las que los prompts unen bloques de color.

use eframe::egui::{Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// Pieza que debe llenar su celda exacta para que los bloques de color encajen.
pub fn es_union(c: char) -> bool {
    matches!(c, '\u{e0b0}' | '\u{e0b2}' | '\u{e0b4}' | '\u{e0b6}')
}

/// Icono de una Nerd Font, o emoji: se centra en su sitio y no sigue la línea del texto.
pub fn es_icono(c: char) -> bool {
    // Entre `e0b0` y `e0d7` están las uniones y sus adornos.
    matches!(c, '\u{e000}'..='\u{e0af}' | '\u{e0d8}'..='\u{f8ff}' | '\u{f0000}'..='\u{ffffd}')
        || es_emoji(c)
}

pub fn es_emoji(c: char) -> bool {
    matches!(c, '\u{1f000}'..='\u{1faff}')
}

/// Sitio de un icono que aprovecha el espacio de detrás: casi todo, para no pegarse al texto.
pub fn con_aire(mut lugar: Rect) -> Rect {
    lugar.set_width(lugar.width() * 0.8);
    lugar
}

/// Dibuja el icono centrado en `lugar`, sin salirse.
pub fn dibujar_icono(pintor: &Painter, lugar: Rect, c: char, fuente: &FontId, color: Color32) {
    /// Aire que deja con los bordes, y cuánto puede crecer sobre el tamaño del texto.
    const OCUPA: Vec2 = Vec2::new(0.95, 0.78);
    const MAX_AUMENTO: f32 = 1.7;
    let galera = pintor.layout_no_wrap(c.to_string(), fuente.clone(), color);
    let tamano = galera.mesh_bounds.size();
    if !(tamano.x > 0.0 && tamano.y > 0.0) {
        return;
    }
    let cabe = lugar.size() * OCUPA / tamano;
    let aumento = cabe.min_elem().min(MAX_AUMENTO);
    // A cuartos de punto, para no llenar la memoria de letras con tamaños casi iguales.
    let puntos = ((fuente.size * aumento * 4.0).floor() / 4.0).max(1.0);
    let fuente = FontId::new(puntos, fuente.family.clone());
    let galera = pintor.layout_no_wrap(c.to_string(), fuente, color);
    let posicion = lugar.center() - galera.mesh_bounds.center().to_vec2();
    pintor.galley(posicion, galera, color);
}

/// Dibuja una flecha o un medio círculo del tamaño exacto de la celda.
pub fn dibujar_union(pintor: &Painter, celda: Rect, c: char, color: Color32) {
    /// Tramos con los que se aproxima el medio círculo.
    const TRAMOS: u8 = 16;
    // El borde se suaviza hacia fuera: sin este recorte asomaría en las filas vecinas.
    let celda = celda.shrink2(Vec2::new(0.0, 0.5));
    let hacia_la_derecha = matches!(c, '\u{e0b0}' | '\u{e0b4}');
    // El lado recto entra un poco en el bloque vecino: así no queda una raya entre ambos.
    let (recto, punta) = if hacia_la_derecha {
        (celda.min.x - 0.5, celda.max.x)
    } else {
        (celda.max.x + 0.5, celda.min.x)
    };
    let mut puntos = vec![Pos2::new(recto, celda.min.y)];
    if matches!(c, '\u{e0b0}' | '\u{e0b2}') {
        puntos.push(Pos2::new(punta, celda.center().y));
    } else {
        for n in 1..TRAMOS {
            let angulo = std::f32::consts::PI * f32::from(n) / f32::from(TRAMOS);
            puntos.push(Pos2::new(
                recto + (punta - recto) * angulo.sin(),
                celda.center().y - celda.height() / 2.0 * angulo.cos(),
            ));
        }
    }
    puntos.push(Pos2::new(recto, celda.max.y));
    pintor.add(Shape::convex_polygon(puntos, color, Stroke::NONE));
}
