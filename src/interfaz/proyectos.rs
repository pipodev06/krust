//! Diálogos para guardar una pestaña como proyecto y para quitar uno.

use eframe::egui;

use super::dialogo;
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

    pub fn mostrar(&mut self, ctx: &egui::Context, zona: egui::Rect) -> Resultado {
        match self {
            Self::Guardar { .. } => self.mostrar_guardar(ctx, zona),
            Self::Quitar(nombre) => {
                let titulo = format!("¿Quitar «{nombre}»?");
                let dialogo = dialogo::Dialogo {
                    titulo: &titulo,
                    aceptar: "Quitar",
                    peligro: true,
                    ..Default::default()
                };
                match dialogo.mostrar(ctx, zona, |ui| {
                    ui.label("Sale de la lista de proyectos. Sus carpetas no se tocan.");
                }) {
                    None => Resultado::Abierto,
                    Some(false) => Resultado::Cerrar,
                    Some(true) => match proyectos::quitar(nombre) {
                        Ok(()) => Resultado::Hecho(format!("Se quitó el proyecto «{nombre}».")),
                        Err(error) => Resultado::Fallo(error),
                    },
                }
            }
        }
    }

    fn mostrar_guardar(&mut self, ctx: &egui::Context, zona: egui::Rect) -> Resultado {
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
        let dialogo = dialogo::Dialogo {
            titulo: "Guardar como proyecto",
            aceptar: boton,
            listo: !limpio.is_empty(),
            ..Default::default()
        };
        let decision = dialogo.mostrar(ctx, zona, |ui| {
            let campo = ui.add(
                egui::TextEdit::singleline(nombre)
                    .hint_text("Nombre")
                    .desired_width(f32::INFINITY),
            );
            if ctx.memory(|m| m.focused().is_none()) {
                campo.request_focus();
            }
            ui.add_space(8.0);
            ui.weak("Comando con el que empieza cada panel (opcional)");
            egui::ScrollArea::vertical()
                .max_height((zona.height() - 240.0).clamp(80.0, 280.0))
                .show(ui, |ui| {
                    for panel in paneles.iter_mut() {
                        ui.add_space(4.0);
                        ui.label(&panel.descripcion);
                        if panel.admite_comando {
                            ui.add(
                                egui::TextEdit::singleline(&mut panel.comando)
                                    .hint_text("pnpm dev")
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY),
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
        });
        match decision {
            None => return Resultado::Abierto,
            Some(false) => return Resultado::Cerrar,
            Some(true) => {}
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
