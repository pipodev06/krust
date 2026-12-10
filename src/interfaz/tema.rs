//! Tema visual: única fuente de colores, espaciado y radios de la interfaz.
//! Los valores salen del sistema de diseño (tokens oscuro y claro).

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, Theme, Visuals, vec2};

/// Radio de controles (`--radius-sm`).
const RADIO_CONTROL: u8 = 6;
/// Radio de tarjetas y ventanas (`--radius-md`).
const RADIO_TARJETA: u8 = 10;

/// Conjunto de colores de un tema.
pub struct Paleta {
    pub fondo: Color32,
    pub superficie: Color32,
    pub superficie_2: Color32,
    pub borde: Color32,
    pub texto: Color32,
    pub texto_tenue: Color32,
    pub primario: Color32,
    pub primario_contraste: Color32,
    pub primario_suave: Color32,
    pub exito: Color32,
    pub advertencia: Color32,
    pub peligro: Color32,
    pub info: Color32,
}

const fn hex(valor: u32) -> Color32 {
    Color32::from_rgb((valor >> 16) as u8, (valor >> 8) as u8, valor as u8)
}

pub const PALETA_OSCURA: Paleta = Paleta {
    fondo: hex(0x0e121b),
    superficie: hex(0x161b27),
    superficie_2: hex(0x1e2533),
    borde: hex(0x2c3546),
    texto: hex(0xe8ebf2),
    texto_tenue: hex(0x9aa5b8),
    primario: hex(0x7d97ff),
    primario_contraste: hex(0x0e121b),
    primario_suave: hex(0x1c2748),
    exito: hex(0x4cc38a),
    advertencia: hex(0xf0a84a),
    peligro: hex(0xf2707c),
    info: hex(0x62b0f5),
};

pub const PALETA_CLARA: Paleta = Paleta {
    fondo: hex(0xf7f8fa),
    superficie: hex(0xffffff),
    superficie_2: hex(0xeef1f5),
    borde: hex(0xd9dee7),
    texto: hex(0x151a26),
    texto_tenue: hex(0x5b6577),
    primario: hex(0x2447d5),
    primario_contraste: hex(0xffffff),
    primario_suave: hex(0xe6ebfd),
    exito: hex(0x17804d),
    advertencia: hex(0xa15c00),
    peligro: hex(0xc22f3d),
    info: hex(0x1668b8),
};

impl Paleta {
    /// Colores ANSI estándar (0 a 7) derivados del tema.
    /// El magenta reutiliza el acento mientras no exista un token propio.
    pub fn ansi(&self, indice: u8) -> Color32 {
        match indice % 8 {
            0 => self.texto_tenue,
            1 => self.peligro,
            2 => self.exito,
            3 => self.advertencia,
            4 => self.primario,
            5 => self.primario,
            6 => self.info,
            _ => self.texto,
        }
    }
}

/// Paleta del tema activo en este momento.
pub fn paleta_actual(ctx: &egui::Context) -> &'static Paleta {
    match ctx.theme() {
        Theme::Dark => &PALETA_OSCURA,
        Theme::Light => &PALETA_CLARA,
    }
}

fn visuales(paleta: &Paleta, base: Visuals) -> Visuals {
    let mut v = base;
    v.panel_fill = paleta.superficie;
    v.window_fill = paleta.superficie;
    v.extreme_bg_color = paleta.fondo;
    v.faint_bg_color = paleta.superficie_2;
    v.window_stroke = Stroke::new(1.0, paleta.borde);
    v.window_corner_radius = CornerRadius::same(RADIO_TARJETA);
    v.menu_corner_radius = CornerRadius::same(RADIO_TARJETA);
    v.selection.bg_fill = paleta.primario_suave;
    v.selection.stroke = Stroke::new(1.0, paleta.primario);
    v.hyperlink_color = paleta.primario;
    v.warn_fg_color = paleta.advertencia;
    v.error_fg_color = paleta.peligro;

    let radio = CornerRadius::same(RADIO_CONTROL);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = paleta.superficie;
    w.noninteractive.bg_stroke = Stroke::new(1.0, paleta.borde);
    w.noninteractive.fg_stroke = Stroke::new(1.0, paleta.texto);
    w.inactive.bg_fill = paleta.superficie_2;
    w.inactive.weak_bg_fill = paleta.superficie_2;
    w.inactive.bg_stroke = Stroke::new(1.0, paleta.borde);
    w.inactive.fg_stroke = Stroke::new(1.0, paleta.texto);
    w.hovered.bg_fill = paleta.primario_suave;
    w.hovered.weak_bg_fill = paleta.primario_suave;
    w.hovered.bg_stroke = Stroke::new(1.0, paleta.primario);
    w.hovered.fg_stroke = Stroke::new(1.5, paleta.texto);
    w.active.bg_fill = paleta.primario;
    w.active.weak_bg_fill = paleta.primario;
    w.active.bg_stroke = Stroke::new(1.0, paleta.primario);
    w.active.fg_stroke = Stroke::new(1.5, paleta.primario_contraste);
    w.open.bg_fill = paleta.superficie_2;
    w.open.weak_bg_fill = paleta.superficie_2;
    for estado in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        estado.corner_radius = radio;
    }
    v
}

/// Registra los dos temas en el contexto: colores, espaciado en escala de 4 px y radios.
/// El tema inicial es el elegido en la configuración (por defecto, el del sistema).
pub fn aplicar(ctx: &egui::Context, preferencia: crate::configuracion::Tema) {
    for (tema, paleta, base) in [
        (Theme::Dark, &PALETA_OSCURA, Visuals::dark()),
        (Theme::Light, &PALETA_CLARA, Visuals::light()),
    ] {
        ctx.style_mut_of(tema, |estilo| {
            estilo.visuals = visuales(paleta, base);
            estilo.spacing.item_spacing = vec2(8.0, 8.0);
            estilo.spacing.button_padding = vec2(12.0, 4.0);
            estilo.spacing.window_margin = Margin::same(16);
        });
    }
    ctx.set_theme(match preferencia {
        crate::configuracion::Tema::Sistema => egui::ThemePreference::System,
        crate::configuracion::Tema::Oscuro => egui::ThemePreference::Dark,
        crate::configuracion::Tema::Claro => egui::ThemePreference::Light,
    });
}
