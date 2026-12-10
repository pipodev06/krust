//! Ventana, dibujo de la grilla y entrada de teclado y ratón.

use eframe::egui;

/// Aplicación principal: por ahora solo una ventana vacía (fase 1 dibujará la grilla).
#[derive(Default)]
pub struct AplicacionColmena;

impl eframe::App for AplicacionColmena {
    fn ui(&mut self, ui: &mut egui::Ui, _marco: &mut eframe::Frame) {
        ui.label("colmena");
    }
}
