//! Tema visual: única fuente de colores, espaciado y radios de la interfaz.
//! Los valores salen del sistema de diseño (tokens oscuro y claro).

use std::sync::RwLock;

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, Theme, Visuals, vec2};

use super::botones;
use crate::configuracion::{Colores, Configuracion, TamanoInterfaz, Tema};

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
    /// Los 16 colores ANSI del esquema; sin ellos se derivan de los colores del tema.
    pub ansi16: Option<[Color32; 16]>,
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
    // Azul, magenta y cian bien separados entre sí.
    ansi16: Some([
        hex(0x2c3546),
        hex(0xf2707c),
        hex(0x4cc38a),
        hex(0xf0a84a),
        hex(0x6c8cff),
        hex(0xc792ea),
        hex(0x4fd1d9),
        hex(0xc9d1e0),
        hex(0x5b6577),
        hex(0xff8f99),
        hex(0x74e0a8),
        hex(0xffc56e),
        hex(0x9db4ff),
        hex(0xdcb3f5),
        hex(0x7fe6ec),
        hex(0xffffff),
    ]),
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
    ansi16: Some([
        hex(0x3a4252),
        hex(0xc22f3d),
        hex(0x17804d),
        hex(0xa15c00),
        hex(0x2447d5),
        hex(0x8e3fc4),
        hex(0x0b7f8f),
        hex(0x5b6577),
        hex(0x6b7587),
        hex(0xd9505d),
        hex(0x2a9a62),
        hex(0xb8740f),
        hex(0x4668ee),
        hex(0xa85fdc),
        hex(0x1f9aae),
        hex(0x2b3342),
    ]),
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

/// Paletas vigentes (oscura y clara). Se reemplazan al cambiar de esquema; cada reemplazo
/// «filtra» unos cientos de bytes, que es irrelevante porque ocurre pocas veces.
static PALETAS: RwLock<(&'static Paleta, &'static Paleta)> =
    RwLock::new((&PALETA_OSCURA, &PALETA_CLARA));

/// Paleta del tema activo en este momento.
pub fn paleta_actual(ctx: &egui::Context) -> &'static Paleta {
    let paletas = *PALETAS.read().unwrap_or_else(|e| e.into_inner());
    match ctx.theme() {
        Theme::Dark => paletas.0,
        Theme::Light => paletas.1,
    }
}

/// Esquema de colores con nombre: fondo, texto, acento y los 16 colores ANSI.
struct Esquema {
    nombre: &'static str,
    oscuro: bool,
    fondo: u32,
    texto: u32,
    primario: u32,
    ansi: [u32; 16],
}

const ESQUEMAS: [Esquema; 6] = [
    Esquema {
        nombre: "dracula",
        oscuro: true,
        fondo: 0x282a36,
        texto: 0xf8f8f2,
        primario: 0xbd93f9,
        ansi: [
            0x21222c, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2,
            0x6272a4, 0xff6e6e, 0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff,
        ],
    },
    Esquema {
        nombre: "nord",
        oscuro: true,
        fondo: 0x2e3440,
        texto: 0xd8dee9,
        primario: 0x88c0d0,
        ansi: [
            0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
            0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4,
        ],
    },
    Esquema {
        nombre: "gruvbox",
        oscuro: true,
        fondo: 0x282828,
        texto: 0xebdbb2,
        primario: 0x83a598,
        ansi: [
            0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984,
            0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2,
        ],
    },
    Esquema {
        nombre: "tokyo-night",
        oscuro: true,
        fondo: 0x1a1b26,
        texto: 0xc0caf5,
        primario: 0x7aa2f7,
        ansi: [
            0x15161e, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6,
            0x414868, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5,
        ],
    },
    Esquema {
        nombre: "solarized-oscuro",
        oscuro: true,
        fondo: 0x002b36,
        texto: 0x839496,
        primario: 0x268bd2,
        ansi: [
            0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
            0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3,
        ],
    },
    Esquema {
        nombre: "solarized-claro",
        oscuro: false,
        fondo: 0xfdf6e3,
        texto: 0x657b83,
        primario: 0x268bd2,
        ansi: [
            0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
            0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3,
        ],
    },
];

/// Nombres de los esquemas disponibles; «krust» es el propio, con tema claro y oscuro.
pub fn es_esquema(nombre: &str) -> bool {
    nombres_de_esquemas().contains(&nombre)
}

pub fn nombres_de_esquemas() -> Vec<&'static str> {
    std::iter::once("krust")
        .chain(ESQUEMAS.iter().map(|e| e.nombre))
        .collect()
}

/// Colores de partida de un esquema, que Ajustes ofrece al empezar a personalizarlo:
/// (fondo, texto, acento y los 16 ANSI). `claro` solo importa para «krust».
pub fn colores_base(esquema: &str, claro: bool) -> (Color32, Color32, Color32, [Color32; 16]) {
    let paleta = match ESQUEMAS.iter().find(|e| e.nombre == esquema) {
        Some(e) => paleta_de(e),
        None if claro => clonar(&PALETA_CLARA),
        None => clonar(&PALETA_OSCURA),
    };
    let ansi = paleta.ansi16.unwrap_or([paleta.texto; 16]);
    (paleta.fondo, paleta.texto, paleta.primario, ansi)
}

fn mezclar(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t)
}

/// Paleta de la interfaz derivada de un esquema de terminal.
fn paleta_de(esquema: &Esquema) -> Paleta {
    let (fondo, texto, primario) = (
        hex(esquema.fondo),
        hex(esquema.texto),
        hex(esquema.primario),
    );
    let ansi: [Color32; 16] = esquema.ansi.map(hex);
    let superficie = mezclar(fondo, texto, 0.05);
    // Los colores de un esquema son para la terminal: en la interfaz, algunos no se leen.
    let visible = |color| legible(color, &[fondo, superficie]);
    let mut paleta = Paleta {
        fondo,
        superficie,
        superficie_2: mezclar(fondo, texto, 0.10),
        borde: mezclar(fondo, texto, 0.20),
        texto,
        texto_tenue: visible(mezclar(texto, fondo, 0.40)),
        primario,
        primario_contraste: fondo,
        primario_suave: mezclar(fondo, primario, 0.25),
        exito: visible(ansi[2]),
        advertencia: visible(ansi[3]),
        peligro: visible(ansi[1]),
        info: visible(ansi[6]),
        ansi16: Some(ansi),
    };
    poner_acento(&mut paleta, primario);
    paleta
}

pub fn color_de_texto(texto: &str) -> Option<Color32> {
    let limpio = texto.trim().trim_start_matches('#');
    (limpio.len() == 6)
        .then(|| u32::from_str_radix(limpio, 16).ok())
        .flatten()
        .map(hex)
}

/// Comprueba que un color escrito como `#rrggbb` sea válido.
pub fn es_color_valido(texto: &str) -> bool {
    color_de_texto(texto).is_some()
}

/// Acentos que Ajustes ofrece a la vista.
pub const ACENTOS: [(&str, &str); 8] = [
    ("Azul", "#4f7cff"),
    ("Celeste", "#22a7d8"),
    ("Turquesa", "#14b8a6"),
    ("Verde", "#3fb76b"),
    ("Ámbar", "#f0a030"),
    ("Naranja", "#f0703a"),
    ("Rosa", "#e85a9b"),
    ("Violeta", "#9b6bff"),
];

/// Contraste entre dos colores según WCAG: de 1 (iguales) a 21 (negro y blanco).
fn contraste(a: Color32, b: Color32) -> f32 {
    let luz = |c: Color32| {
        let c = egui::Rgba::from(c);
        0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b()
    };
    let (a, b) = (luz(a), luz(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Colores de una pestaña teñida: el fondo en cada estado y un texto que se lee en todos.
pub struct Tinte {
    pub fondo: Color32,
    pub encima: Color32,
    pub activa: Color32,
    pub texto: Color32,
}

impl Tinte {
    pub fn nuevo(paleta: &Paleta, color: Color32) -> Self {
        let con = |cuanto| mezclar(paleta.superficie, color, cuanto);
        let (fondo, encima, activa) = (con(0.12), con(0.2), con(0.28));
        Self {
            fondo,
            encima,
            activa,
            texto: legible(color, &[fondo, encima, activa]),
        }
    }
}

/// Blanco o negro: el que mejor se ve encima de `color`.
pub fn color_encima(color: Color32) -> Color32 {
    if contraste(color, Color32::WHITE) > contraste(color, Color32::BLACK) {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

/// Contraste que hace falta para leer un texto.
const LEGIBLE: f32 = 4.5;

/// El tono más cercano a `color` que se lee sobre todos los `fondos`.
pub fn legible(color: Color32, fondos: &[Color32]) -> Color32 {
    let peor = |c: Color32| {
        let contrastes = fondos.iter().map(|f| contraste(c, *f));
        contrastes.fold(f32::INFINITY, f32::min)
    };
    let hacia = if peor(Color32::WHITE) > peor(Color32::BLACK) {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    (0..=20)
        .map(|n| mezclar(color, hacia, n as f32 / 20.0))
        .find(|c| peor(*c) >= LEGIBLE)
        .unwrap_or(hacia)
}

/// Cambia el acento y lo que sale de él. Un mismo color no se lee en claro y en oscuro: cada tema
/// usa el tono más cercano que sí.
fn poner_acento(paleta: &mut Paleta, color: Color32) {
    // El tercero es, más o menos, el fondo de lo seleccionado: sin contarlo, quedaría sin fondo.
    let suave = mezclar(paleta.superficie, color, 0.2);
    let color = legible(color, &[paleta.fondo, paleta.superficie, suave]);
    paleta.primario = color;
    paleta.primario_suave = [0.25, 0.2, 0.15, 0.1, 0.05]
        .map(|t| mezclar(paleta.superficie, color, t))
        .into_iter()
        .find(|suave| contraste(color, *suave) >= LEGIBLE)
        .unwrap_or(paleta.superficie);
    paleta.primario_contraste = legible(paleta.primario_contraste, &[color]);
}

/// Aplica los colores sueltos del usuario encima de una paleta.
fn con_colores(mut paleta: Paleta, colores: &Colores) -> Paleta {
    if let Some(c) = color_de_texto(&colores.fondo) {
        paleta.fondo = c;
        paleta.primario_contraste = c;
    }
    if let Some(c) = color_de_texto(&colores.texto) {
        paleta.texto = c;
    }
    if let Some(c) = color_de_texto(&colores.primario) {
        poner_acento(&mut paleta, c);
    }
    if colores.ansi.len() == 16 {
        let mut tabla = paleta.ansi16.unwrap_or([Color32::BLACK; 16]);
        for (destino, texto) in tabla.iter_mut().zip(&colores.ansi) {
            if let Some(c) = color_de_texto(texto) {
                *destino = c;
            }
        }
        paleta.ansi16 = Some(tabla);
    }
    paleta
}

fn clonar(p: &Paleta) -> Paleta {
    Paleta {
        ansi16: p.ansi16,
        ..Paleta { ..*p }
    }
}

/// Pone la manito sobre todo lo que se puede pulsar. egui solo sabe hacerlo con sus botones, y aquí
/// hay filas, casillas y pestañas dibujadas a mano.
pub fn mostrar_lo_pulsable(ctx: &egui::Context) {
    ctx.on_end_pass(
        "manito",
        std::sync::Arc::new(|ui| {
            let sobre_algo = ui.ctx().viewport(|v| {
                let libre = v.output.cursor_icon == egui::CursorIcon::Default
                    && v.interact_widgets.dragged.is_none();
                let puntero = v.input.pointer.hover_pos();
                libre
                    && v.hits.click.as_ref().is_some_and(|w| {
                        w.enabled
                            // Lo que además se arrastra es un fondo: la barra de título, un diálogo.
                            && !w.sense.senses_drag()
                            // El fondo de un menú también recibe clics.
                            && w.id != w.layer_id.id.with("move")
                            && puntero.is_some_and(|p| w.interact_rect.contains(p))
                    })
            });
            if sobre_algo {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }),
    );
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
    v.weak_text_color = Some(paleta.texto_tenue);
    v.warn_fg_color = paleta.advertencia;
    v.error_fg_color = paleta.peligro;
    // Fijo: con parpadeo y pegado al texto de ayuda de un campo vacío, no se encuentra.
    v.text_cursor.blink = false;
    v.text_cursor.stroke = Stroke::new(2.0, paleta.primario);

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
    // El borde del color de acción es solo del que tiene el teclado.
    w.hovered.bg_stroke = Stroke::new(1.0, paleta.texto_tenue);
    w.hovered.fg_stroke = Stroke::new(1.5, paleta.texto);
    w.active.bg_fill = paleta.primario_suave;
    w.active.weak_bg_fill = paleta.primario_suave;
    w.active.bg_stroke = Stroke::new(1.0, paleta.primario);
    // También es el color de la barra de desplazamiento mientras se arrastra.
    w.active.fg_stroke = Stroke::new(1.5, paleta.texto);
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

/// Alto de un control, de su relleno y del texto normal.
fn medidas(tamano: TamanoInterfaz) -> (f32, egui::Vec2, f32) {
    match tamano {
        TamanoInterfaz::Compacto => (28.0, vec2(10.0, 4.0), TEXTO),
        TamanoInterfaz::Normal => (32.0, vec2(12.0, 6.0), TEXTO + 1.0),
        TamanoInterfaz::Comodo => (36.0, vec2(14.0, 7.0), TEXTO + 2.0),
    }
}

/// Tamaño del texto en la interfaz compacta, con el que están medidas las filas dibujadas a mano.
const TEXTO: f32 = 13.0;

/// Cuánto crecen las filas dibujadas a mano con el tamaño elegido.
pub fn escala(ui: &egui::Ui) -> f32 {
    egui::TextStyle::Body.resolve(ui.style()).size / TEXTO
}

/// Letra de la interfaz, de un tamaño medido para la compacta.
pub fn letra(ui: &egui::Ui, tam: f32) -> egui::FontId {
    egui::FontId::proportional(tam * escala(ui))
}

/// Alto de una fila de lista.
pub fn alto_de_fila(ui: &egui::Ui) -> f32 {
    ui.spacing().interact_size.y - 4.0
}

/// Campo de texto de una línea. Por defecto, egui pega el texto arriba en lugar de centrarlo.
pub fn campo(texto: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(texto).align(egui::Align2::LEFT_CENTER)
}

/// Al abrirse un diálogo, el teclado va a ese campo, con el cursor al final de lo que ya tenga.
pub fn enfocar_al_abrir(ui: &egui::Ui, campo: &egui::Response, texto: &str) {
    if ui.memory(|m| m.focused().is_some()) {
        return;
    }
    campo.request_focus();
    let fin = egui::text::CCursor::new(texto.chars().count());
    let mut estado = egui::text_edit::TextEditState::default();
    let rango = egui::text::CCursorRange::one(fin);
    estado.cursor.set_char_range(Some(rango));
    estado.store(ui.ctx(), campo.id);
}

/// Nombre de una fila de un formulario, a la altura del primer control aunque la fila tenga varios.
pub fn etiqueta_de_fila(ui: &mut egui::Ui, texto: &str) -> egui::Response {
    ui.vertical(|ui| ui.horizontal(|ui| ui.label(texto)).inner)
        .inner
}

/// Texto atenuado en el centro, como el de una vista sin nada que mostrar.
pub fn nota_centrada(ui: &mut egui::Ui, texto: &str) {
    ui.vertical_centered(|ui| ui.weak(texto));
}

/// Borde del control que tiene el teclado, en los dibujados a mano.
pub fn marcar_foco(ui: &egui::Ui, resp: &egui::Response) {
    if resp.gained_focus() {
        resp.scroll_to_me(None);
    }
    if resp.has_focus() {
        let trazo = Stroke::new(2.0, ui.visuals().hyperlink_color);
        let dentro = egui::StrokeKind::Inside;
        ui.painter().rect_stroke(resp.rect, 4.0, trazo, dentro);
    }
}

/// Registra los dos temas en el contexto: colores, espaciado en escala de 4 px y radios.
/// El tema inicial es el elegido en la configuración (por defecto, el del sistema).
pub fn aplicar(ctx: &egui::Context, configuracion: &Configuracion) {
    let esquema = ESQUEMAS.iter().find(|e| e.nombre == configuracion.esquema);
    let (oscura, clara) = match esquema {
        Some(e) => (paleta_de(e), paleta_de(e)),
        None => (clonar(&PALETA_OSCURA), clonar(&PALETA_CLARA)),
    };
    let oscura: &'static Paleta = Box::leak(Box::new(con_colores(oscura, &configuracion.colores)));
    let clara: &'static Paleta = Box::leak(Box::new(con_colores(clara, &configuracion.colores)));
    *PALETAS.write().unwrap_or_else(|e| e.into_inner()) = (oscura, clara);

    botones::fijar_estilo(ctx, configuracion.botones);
    let (alto, relleno, texto) = medidas(configuracion.tamano_interfaz);
    for (tema, paleta, base) in [
        (Theme::Dark, oscura, Visuals::dark()),
        (Theme::Light, clara, Visuals::light()),
    ] {
        ctx.style_mut_of(tema, |estilo| {
            estilo.visuals = visuales(paleta, base);
            estilo.spacing.item_spacing = vec2(8.0, 8.0);
            estilo.spacing.button_padding = relleno;
            estilo.spacing.interact_size.y = alto;
            for (clase, tam) in [
                (egui::TextStyle::Small, texto - 3.0),
                (egui::TextStyle::Body, texto),
                (egui::TextStyle::Button, texto),
                (egui::TextStyle::Heading, texto + 5.0),
            ] {
                estilo
                    .text_styles
                    .insert(clase, egui::FontId::proportional(tam));
            }
            estilo.spacing.window_margin = Margin::same(16);
            // Con su propio espacio no tapa el contenido, y el mouse encima solo la aclara un poco.
            estilo.spacing.scroll = egui::style::ScrollStyle {
                bar_width: 6.0,
                floating_width: 4.0,
                floating_allocated_width: 8.0,
                handle_min_length: 24.0,
                active_background_opacity: 0.0,
                interact_background_opacity: 0.0,
                dormant_handle_opacity: 0.2,
                active_handle_opacity: 0.3,
                interact_handle_opacity: 0.5,
                ..egui::style::ScrollStyle::floating()
            };
        });
    }
    // Un esquema con nombre fija si la interfaz es clara u oscura; «krust» sigue la preferencia.
    ctx.set_theme(match (esquema, configuracion.tema) {
        (Some(e), _) if e.oscuro => egui::ThemePreference::Dark,
        (Some(_), _) => egui::ThemePreference::Light,
        (None, Tema::Sistema) => egui::ThemePreference::System,
        (None, Tema::Oscuro) => egui::ThemePreference::Dark,
        (None, Tema::Claro) => egui::ThemePreference::Light,
    });
}

/// Ventana interior con la barra de título baja. La que cambia de título lleva su propio `id`.
pub fn ventana(ctx: &egui::Context, titulo: &str) -> egui::Window<'static> {
    let marco = egui::Frame::window(&ctx.global_style()).inner_margin(Margin::symmetric(16, 4));
    let texto = egui::TextStyle::Body.resolve(&ctx.global_style()).size;
    egui::Window::new(egui::RichText::new(titulo).size(texto + 1.0))
        .title_frame(marco)
        .collapsible(false)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn cualquier_acento_se_lee_en_todos_los_temas() {
        let mut paletas: Vec<Paleta> = ESQUEMAS.iter().map(paleta_de).collect();
        paletas.extend([clonar(&PALETA_OSCURA), clonar(&PALETA_CLARA)]);
        let sueltos = ["#000000", "#ffffff", "#808080", "#ffff00", "#0000ff"];
        for base in &paletas {
            let p = base;
            for color in [
                p.primario,
                p.texto_tenue,
                p.exito,
                p.advertencia,
                p.peligro,
                p.info,
            ] {
                for fondo in [p.fondo, p.superficie] {
                    assert!(contraste(color, fondo) >= 4.4, "{color:?} {fondo:?}");
                }
            }
            for color in ACENTOS.iter().map(|a| a.1).chain(sueltos) {
                let mut p = clonar(base);
                poner_acento(&mut p, color_de_texto(color).unwrap());
                for fondo in [p.fondo, p.superficie, p.primario_suave] {
                    assert!(contraste(p.primario, fondo) >= 4.4, "{color} {fondo:?}");
                }
                assert!(
                    contraste(p.primario_contraste, p.primario) >= 4.4,
                    "{color}"
                );
                let t = Tinte::nuevo(base, color_de_texto(color).unwrap());
                for fondo in [t.fondo, t.encima, t.activa] {
                    assert!(contraste(t.texto, fondo) >= 4.4, "{color} {fondo:?}");
                }
            }
        }
    }

    #[test]
    fn un_acento_que_ya_se_lee_no_cambia() {
        let azul = hex(0x7d97ff);
        assert_eq!(legible(azul, &[PALETA_OSCURA.fondo]), azul);
        assert!((contraste(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.1);
    }
}
