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
        let mut decision = marco(ctx, zona, clave, self.titulo, self.ancho, |ui| {
            contenido(ui);
            botones(ui, |ui| {
                let mut decision = None;
                let principal = boton_principal(ui, self.aceptar, self.peligro, self.listo);
                if principal.clicked() {
                    decision = Some(true);
                }
                let cancelar = ui.button("Cancelar");
                if cancelar.clicked() {
                    decision = Some(false);
                }
                enfocar_boton(if self.intro && self.listo {
                    &principal
                } else {
                    &cancelar
                });
                decision
            })
        });
        // En una casilla u otro botón, Intro lo pulsa y nada más.
        let en_otro_control = ctx.memory(|m| m.focused().is_some()) && !ctx.text_edit_focused();
        let (intro, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            )
        });
        if escape {
            decision = Some(false);
        } else if decision.is_none() && intro && self.intro && self.listo && !en_otro_control {
            decision = Some(true);
        }
        decision
    }
}

/// Botón que más interesa: con el color de acción, o en rojo si cierra o quita algo.
pub fn boton_principal(
    ui: &mut egui::Ui,
    texto: &str,
    peligro: bool,
    listo: bool,
) -> egui::Response {
    let paleta = tema::paleta_actual(ui.ctx());
    let fondo = if peligro {
        paleta.peligro
    } else {
        paleta.primario
    };
    let texto = egui::RichText::new(texto).color(paleta.primario_contraste);
    let resp = ui.add_enabled(listo, egui::Button::new(texto).fill(fondo));
    if resp.has_focus() {
        // Su borde de siempre no se distingue del relleno.
        let trazo = egui::Stroke::new(2.0, paleta.texto);
        let fuera = egui::StrokeKind::Outside;
        ui.painter()
            .rect_stroke(resp.rect.expand(1.0), 6.0, trazo, fuera);
    }
    resp
}

/// Si ningún control del diálogo tiene el teclado, lo toma ese botón: es el que pulsará Intro.
pub fn enfocar_boton(boton: &egui::Response) {
    if boton.ctx.memory(|m| m.focused().is_none()) {
        boton.request_focus();
        boton.ctx.request_repaint();
    }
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
    // Al pasar del último botón, Tab iría a lo que está detrás del velo: vuelve al primer control.
    let detras = ctx.memory(|m| m.focused()).filter(|con_foco| {
        !ctx.text_edit_focused()
            && ctx
                .read_response(*con_foco)
                .is_some_and(|r| r.layer_id.order < egui::Order::Foreground)
    });
    if let Some(detras) = detras {
        ctx.memory_mut(|m| m.surrender_focus(detras));
    }
    let da_la_vuelta = detras.is_some() && !ctx.input(|i| i.modifiers.shift);
    let libre = zona.width() - 4.0 * f32::from(MARGEN);
    // No es `egui::Modal` porque ese bloquea la ventana entera, también las pestañas.
    egui::Area::new(id)
        .kind(egui::UiKind::Modal)
        .order(egui::Order::Foreground)
        .sense(egui::Sense::hover())
        .constrain_to(zona)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            if da_la_vuelta {
                // Un paso que no se ve, delante del primer control: egui da el teclado al siguiente.
                let paso = ui.scope_id().with("paso");
                let capa = ui.layer_id();
                ctx.memory_mut(|m| {
                    m.request_focus(paso);
                    m.move_focus(egui::FocusDirection::Next);
                    m.interested_in_focus(paso, capa);
                });
            }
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

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Un cuadro con un botón detrás del diálogo y, dentro, una casilla.
    fn cuadro(ctx: &egui::Context, tecla: Option<egui::Key>, casilla: &mut bool) -> Option<bool> {
        let eventos = tecla.map(|key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let entrada = egui::RawInput {
            events: eventos.into_iter().collect(),
            focused: true,
            ..Default::default()
        };
        let mut decision = None;
        let mut salida = ctx.run_ui(entrada, |ui| {
            assert!(!ui.button("Detrás").clicked());
            let dialogo = Dialogo {
                titulo: "¿Quitar?",
                ..Default::default()
            };
            let zona = ui.max_rect();
            let ctx = ui.ctx().clone();
            decision = decision.or(dialogo.mostrar(&ctx, zona, |ui| {
                ui.checkbox(casilla, "Cerrar también sus sesiones");
            }));
        });
        // Sin ventana no hay a quién dárselas, y egui no deja soltarlas sin más.
        salida.textures_delta.clear();
        decision
    }

    #[test]
    fn intro_no_acepta_desde_una_casilla_ni_tab_sale_del_dialogo() {
        use egui::Key::{Enter, Tab};
        let ctx = egui::Context::default();
        let mut casilla = false;
        let mut marcas = 0;
        // Sin tocar nada, Intro acepta.
        for _ in 0..3 {
            assert_eq!(cuadro(&ctx, None, &mut casilla), None);
        }
        assert_eq!(cuadro(&ctx, Some(Enter), &mut casilla), Some(true));
        // Con Tab se recorren los controles del diálogo; el de detrás comprueba que no se pulsa.
        for _ in 0..8 {
            cuadro(&ctx, Some(Tab), &mut casilla);
            cuadro(&ctx, None, &mut casilla);
            let antes = casilla;
            let decision = cuadro(&ctx, Some(Enter), &mut casilla);
            if casilla == antes {
                assert!(decision.is_some());
            } else {
                assert_eq!(decision, None);
                marcas += 1;
            }
        }
        assert!(marcas > 0);
    }
}
