//! Ventana, dibujo de la grilla y entrada de teclado y ratón.

mod tema;
mod vista_terminal;

use eframe::egui;

use crate::terminal::grilla::Grilla;

const TAMANO_FUENTE: f32 = 14.0;

/// Aplicación principal: por ahora dibuja una grilla de ejemplo (fase 1).
pub struct AplicacionColmena {
    grilla: Grilla,
    /// Columnas y filas visibles en el cuadro anterior.
    visibles: (usize, usize),
}

impl AplicacionColmena {
    pub fn nueva(contexto: &egui::Context) -> Self {
        tema::aplicar(contexto);
        Self {
            grilla: Grilla::ejemplo(),
            visibles: (0, 0),
        }
    }
}

impl eframe::App for AplicacionColmena {
    fn ui(&mut self, ui: &mut egui::Ui, _marco: &mut eframe::Frame) {
        let paleta = tema::paleta_actual(ui.ctx());

        egui::Panel::bottom("barra_estado").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("colmena · grilla de ejemplo").color(paleta.texto_tenue),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let oscuro = ui.ctx().theme() == egui::Theme::Dark;
                    let etiqueta = if oscuro { "Tema oscuro" } else { "Tema claro" };
                    if ui.button(etiqueta).clicked() {
                        let nuevo = if oscuro {
                            egui::Theme::Light
                        } else {
                            egui::Theme::Dark
                        };
                        ui.ctx().set_theme(nuevo);
                    }
                    ui.label(
                        egui::RichText::new(format!("{} × {}", self.visibles.0, self.visibles.1))
                            .color(paleta.texto_tenue),
                    );
                });
            });
        });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let medidas = vista_terminal::dibujar(ui, &self.grilla, paleta, TAMANO_FUENTE);
                self.visibles = (medidas.columnas, medidas.filas);
            });
    }
}
