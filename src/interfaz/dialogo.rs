//! Diálogos de Krust: título sin barra, contenido y botones a la derecha, sobre un velo que cubre
//! solo su zona. El de una pestaña deja libres las demás.

use eframe::egui;

use super::tema;

const MARGEN: i8 = 16;

/// Pregunta con un botón principal y «Cancelar».
pub struct Dialogo<'a> {
    pub titulo: &'a str,
    /// Lo distingue de los demás aunque el título cambie mientras está abierto; vacía, usa el título.
    pub clave: &'a str,
    /// Texto del botón principal.
    pub aceptar: &'a str,
    /// Cierra o quita algo: el botón principal va en rojo.
    pub peligro: bool,
    /// Se puede aceptar ya.
    pub listo: bool,
    /// Intro acepta. Sin él hay que elegir el botón.
    pub intro: bool,
    pub ancho: f32,
}

impl Default for Dialogo<'_> {
    fn default() -> Self {
        Self {
            titulo: "",
            clave: "",
            aceptar: "Aceptar",
            peligro: false,
            listo: true,
            intro: true,
            ancho: 360.0,
        }
    }
}

impl Dialogo<'_> {
    /// `Some(true)` si se aceptó, `Some(false)` si se canceló (también con Escape).
    pub fn mostrar(
        self,
        ctx: &egui::Context,
        zona: egui::Rect,
        contenido: impl FnOnce(&mut egui::Ui),
    ) -> Option<bool> {
        let clave = if self.clave.is_empty() {
            self.titulo
        } else {
            self.clave
        };
        let (mut decision, en_cancelar) = marco(ctx, zona, clave, self.titulo, self.ancho, |ui| {
            contenido(ui);
            botones(ui, |ui| {
                let mut decision = None;
                let principal = boton_principal(ui, self.aceptar, self.peligro);
                if ui.add_enabled(self.listo, principal).clicked() {
                    decision = Some(true);
                }
                let cancelar = ui.button("Cancelar");
                if cancelar.clicked() {
                    decision = Some(false);
                }
                (decision, cancelar.has_focus())
            })
        });
        let (intro, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            )
        });
        if escape {
            decision = Some(false);
        } else if decision.is_none() && intro && self.intro && self.listo && !en_cancelar {
            decision = Some(true);
        }
        decision
    }
}

/// Botón que más interesa: con el color de acción, o en rojo si cierra o quita algo.
pub fn boton_principal(ui: &egui::Ui, texto: &str, peligro: bool) -> egui::Button<'static> {
    let paleta = tema::paleta_actual(ui.ctx());
    let fondo = if peligro {
        paleta.peligro
    } else {
        paleta.primario
    };
    egui::Button::new(egui::RichText::new(texto).color(paleta.primario_contraste)).fill(fondo)
}

/// Fila de botones del final. Se agregan de derecha a izquierda, empezando por el principal.
pub fn botones<R>(ui: &mut egui::Ui, agregar: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let derecha = egui::Layout::right_to_left(egui::Align::Center);
        ui.with_layout(derecha, agregar).inner
    })
    .inner
}

/// Velo sobre `zona` y, en su centro, el recuadro con el título y el contenido.
pub fn marco<R>(
    ctx: &egui::Context,
    zona: egui::Rect,
    clave: &str,
    titulo: &str,
    ancho: f32,
    contenido: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let paleta = tema::paleta_actual(ctx);
    let id = egui::Id::unique(("dialogo", clave));
    let cuadro = ctx.cumulative_frame_nr();
    // Cada ventana cuenta sus propios cuadros.
    let visto = id.with(ctx.viewport_id());
    let anterior = ctx.data_mut(|d| {
        let anterior = d.get_temp::<u64>(visto);
        d.insert_temp(visto, cuadro);
        anterior
    });
    if anterior.is_none_or(|a| a + 1 < cuadro) {
        // Al abrirse, la terminal suelta el teclado: si no, Tab no llegaría a los botones.
        ctx.memory_mut(|m| {
            if let Some(con_foco) = m.focused() {
                m.surrender_focus(con_foco);
            }
        });
    }
    let libre = zona.width() - 4.0 * f32::from(MARGEN);
    // No es `egui::Modal` porque ese bloquea la ventana entera, también las pestañas.
    egui::Area::new(id)
        .kind(egui::UiKind::Modal)
        .order(egui::Order::Foreground)
        .sense(egui::Sense::hover())
        .constrain_to(zona)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            // Se queda con los clics, para que no lleguen a la terminal de debajo.
            ui.interact(
                zona,
                ui.scope_id().with("velo"),
                egui::Sense::CLICK | egui::Sense::DRAG,
            );
            ui.painter()
                .rect_filled(zona, 0.0, egui::Color32::from_black_alpha(100));
            egui::Frame::window(ui.style())
                .inner_margin(MARGEN)
                .show(ui, |ui| {
                    ui.set_width(ancho.min(libre).max(120.0));
                    let titulo = egui::RichText::new(titulo)
                        .size(15.0 * tema::escala(ui))
                        .color(paleta.texto);
                    ui.add(egui::Label::new(titulo.strong()).wrap());
                    contenido(ui)
                })
                .inner
        })
        .inner
}
