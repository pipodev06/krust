//! Diálogos para guardar una pestaña como proyecto y para quitar uno.

use eframe::egui;

use crate::proyectos::{self, Proyecto, limpiar_nombre, mismo_nombre};
use crate::sesion::PestanaGuardada;

/// Un panel de la pestaña que se guarda.
pub struct PanelDeProyecto {
    pub descripcion: String,
    /// Su programa es de este equipo: puede empezar con un comando. En una conexión se escribiría
    /// donde se pide la contraseña.
    pub admite_comando: bool,
    pub comando: String,
}

pub enum Dialogo {
    Guardar {
        nombre: String,
        pestana: PestanaGuardada,
        paneles: Vec<PanelDeProyecto>,
        existentes: Vec<Proyecto>,
        error: Option<String>,
    },
    Quitar(String),
}

pub enum Resultado {
    Abierto,
    Cerrar,
    /// Se hizo; el texto lo confirma.
    Hecho(String),
    Fallo(String),
}

impl Dialogo {
    /// Al guardar de nuevo una pestaña que salió de un proyecto, propone los comandos que el usuario
    /// le puso.
    pub fn guardar(
        nombre: String,
        pestana: PestanaGuardada,
        mut paneles: Vec<PanelDeProyecto>,
        existentes: Vec<Proyecto>,
    ) -> Self {
        let anterior = existentes.iter().find(|p| mismo_nombre(&p.nombre, &nombre));
        if let Some(anterior) = anterior.filter(|p| p.comandos.len() == paneles.len()) {
            for (panel, comando) in paneles.iter_mut().zip(&anterior.comandos) {
                if panel.admite_comando {
                    panel.comando.clone_from(comando);
                }
            }
        }
        Self::Guardar {
            nombre,
            pestana,
            paneles,
            existentes,
            error: None,
        }
    }

    pub fn mostrar(&mut self, ctx: &egui::Context) -> Resultado {
        // Con el foco en un botón, Intro es suyo: puede ser «Cancelar».
        let en_boton = ctx.memory(|m| m.focused().is_some()) && !ctx.text_edit_focused();
        let (intro, escape) = ctx.input_mut(|i| {
            (
                !en_boton && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            )
        });
        if escape {
            return Resultado::Cerrar;
        }
        match self {
            Self::Guardar { .. } => self.mostrar_guardar(ctx, intro),
            Self::Quitar(nombre) => {
                let mensaje = format!("El proyecto «{nombre}» se quitará de la lista.");
                match ventana(ctx, "Quitar proyecto", "Quitar", true, |ui| {
                    ui.label(mensaje);
                }) {
                    Some(false) => Resultado::Cerrar,
                    None if !intro => Resultado::Abierto,
                    _ => match proyectos::quitar(nombre) {
                        Ok(()) => Resultado::Hecho(format!("Se quitó el proyecto «{nombre}».")),
                        Err(error) => Resultado::Fallo(error),
                    },
                }
            }
        }
    }

    fn mostrar_guardar(&mut self, ctx: &egui::Context, intro: bool) -> Resultado {
        let Self::Guardar {
            nombre,
            pestana,
            paneles,
            existentes,
            error,
        } = self
        else {
            return Resultado::Cerrar;
        };
        let limpio = limpiar_nombre(nombre);
        let existe = existentes.iter().any(|p| mismo_nombre(&p.nombre, &limpio));
        let boton = if existe { "Reemplazar" } else { "Guardar" };
        let decision = ventana(
            ctx,
            "Guardar como proyecto",
            boton,
            !limpio.is_empty(),
            |ui| {
                let campo = ui.add(
                    egui::TextEdit::singleline(nombre)
                        .hint_text("Nombre")
                        .desired_width(360.0),
                );
                if ctx.memory(|m| m.focused().is_none()) {
                    campo.request_focus();
                }
                ui.add_space(8.0);
                ui.weak("Comando con el que empieza cada panel (opcional)");
                egui::ScrollArea::vertical()
                    .max_height(280.0)
                    .show(ui, |ui| {
                        for panel in paneles.iter_mut() {
                            ui.add_space(4.0);
                            ui.label(&panel.descripcion);
                            if panel.admite_comando {
                                ui.add(
                                    egui::TextEdit::singleline(&mut panel.comando)
                                        .hint_text("pnpm dev")
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(360.0),
                                );
                            } else {
                                ui.weak("Se conecta al pulsar Intro.");
                            }
                        }
                    });
                ui.add_space(4.0);
                ui.weak("Se guardan sin cifrar: no escribas contraseñas.");
                if let Some(error) = error {
                    ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                }
            },
        );
        let guardar = match decision {
            Some(guardar) => guardar,
            None => intro && !limpio.is_empty(),
        };
        if decision == Some(false) {
            return Resultado::Cerrar;
        }
        if !guardar {
            return Resultado::Abierto;
        }
        let proyecto = Proyecto {
            nombre: limpio.clone(),
            enfocado: pestana.enfocado,
            comandos: paneles
                .iter()
                .map(|p| p.comando.trim().to_owned())
                .collect(),
            contenido: pestana.contenido.clone(),
        };
        match proyectos::guardar(proyecto) {
            Ok(()) => Resultado::Hecho(format!("Proyecto «{limpio}» guardado.")),
            Err(e) => {
                *error = Some(e);
                Resultado::Abierto
            }
        }
    }
}

/// Ventana con un botón de aceptar y otro de cancelar. `None` si no se pulsó ninguno.
pub(super) fn ventana(
    ctx: &egui::Context,
    titulo: &str,
    aceptar: &str,
    listo: bool,
    contenido: impl FnOnce(&mut egui::Ui),
) -> Option<bool> {
    let mut decision = None;
    egui::Window::new(titulo)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            contenido(ui);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(listo, egui::Button::new(aceptar)).clicked() {
                    decision = Some(true);
                }
                if ui.button("Cancelar").clicked() {
                    decision = Some(false);
                }
            });
        });
    decision
}
