//! Ventana, dibujo de la grilla y entrada de teclado y ratón.

mod entrada;
mod tema;
mod vista_terminal;

use eframe::egui;

use crate::pty::{EventoPty, SesionPty};
use crate::terminal::grilla::Grilla;
use crate::terminal::provisional::InterpreteProvisional;

const TAMANO_FUENTE: f32 = 14.0;
const COLUMNAS_INICIALES: usize = 120;
const FILAS_INICIALES: usize = 32;

/// Aplicación principal: conecta el shell con la grilla y la ventana.
pub struct AplicacionColmena {
    grilla: Grilla,
    interprete: InterpreteProvisional,
    sesion: Option<SesionPty>,
    /// Mensaje que se muestra en la barra de estado (error o fin del shell).
    aviso: Option<String>,
}

impl AplicacionColmena {
    pub fn nueva(contexto: &egui::Context) -> Self {
        tema::aplicar(contexto);

        let para_redibujar = contexto.clone();
        let resultado = SesionPty::iniciar(
            COLUMNAS_INICIALES as u16,
            FILAS_INICIALES as u16,
            move || para_redibujar.request_repaint(),
        );
        let (sesion, aviso) = match resultado {
            Ok(sesion) => (Some(sesion), None),
            Err(error) => (None, Some(error)),
        };

        Self {
            grilla: Grilla::nueva(COLUMNAS_INICIALES, FILAS_INICIALES),
            interprete: InterpreteProvisional::nuevo(),
            sesion,
            aviso,
        }
    }

    /// Vuelca en la grilla lo que el shell ha escrito desde el cuadro anterior.
    fn leer_salida(&mut self) {
        let Some(sesion) = &mut self.sesion else {
            return;
        };
        while let Ok(evento) = sesion.receptor.try_recv() {
            match evento {
                EventoPty::Datos(bytes) => {
                    self.interprete.procesar(&mut self.grilla, &bytes);
                    let respuestas = self.interprete.tomar_respuestas();
                    if !respuestas.is_empty() {
                        sesion.escribir(&respuestas);
                    }
                }
                EventoPty::Terminado => {
                    self.aviso = Some("El shell terminó. Cierra la ventana para salir.".into());
                    self.sesion = None;
                    return;
                }
            }
        }
    }

    fn enviar_entrada(&mut self, ctx: &egui::Context) {
        let bytes = ctx.input(|i| entrada::bytes_de_eventos(&i.events));
        if let (false, Some(sesion)) = (bytes.is_empty(), &mut self.sesion) {
            sesion.escribir(&bytes);
        }
    }
}

impl eframe::App for AplicacionColmena {
    fn ui(&mut self, ui: &mut egui::Ui, _marco: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let paleta = tema::paleta_actual(&ctx);

        self.leer_salida();
        self.enviar_entrada(&ctx);

        egui::Panel::bottom("barra_estado").show(ui, |ui| {
            ui.horizontal(|ui| {
                let (texto, color) = match &self.aviso {
                    Some(aviso) => (aviso.as_str(), paleta.peligro),
                    None => ("colmena", paleta.texto_tenue),
                };
                ui.label(egui::RichText::new(texto).color(color));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let oscuro = ctx.theme() == egui::Theme::Dark;
                    let etiqueta = if oscuro { "Tema oscuro" } else { "Tema claro" };
                    if ui.button(etiqueta).clicked() {
                        ctx.set_theme(if oscuro {
                            egui::Theme::Light
                        } else {
                            egui::Theme::Dark
                        });
                    }
                    ui.label(
                        egui::RichText::new(format!(
                            "{} × {}",
                            self.grilla.columnas, self.grilla.filas
                        ))
                        .color(paleta.texto_tenue),
                    );
                });
            });
        });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let medidas = vista_terminal::dibujar(ui, &self.grilla, paleta, TAMANO_FUENTE);
                let (columnas, filas) = (medidas.columnas, medidas.filas);
                let cambio = columnas > 0
                    && filas > 0
                    && (columnas, filas) != (self.grilla.columnas, self.grilla.filas);
                if cambio {
                    self.grilla.redimensionar(columnas, filas);
                    if let Some(sesion) = &self.sesion {
                        sesion.redimensionar(columnas as u16, filas as u16);
                    }
                }
            });
    }
}
