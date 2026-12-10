//! Ventana de ajustes: edita la configuración y la aplica en vivo.

use eframe::egui;

use crate::configuracion::{AnchoPestanas, Configuracion, Tema};
use crate::terminal::grilla::FormaCursor;

/// Lo que el usuario pidió en la ventana de ajustes.
pub enum Resultado {
    /// Pulsó «Guardar»: esta es la configuración nueva, ya escrita en el archivo.
    Guardada(Box<Configuracion>),
    /// Pulsó «Recargar»: hay que leer de nuevo el archivo.
    Recargar,
}

#[derive(Default)]
pub struct Ajustes {
    pub abierta: bool,
    borrador: Configuracion,
    mensaje: Option<String>,
}

impl Ajustes {
    /// Abre la ventana con una copia de la configuración vigente.
    pub fn abrir(&mut self, actual: &Configuracion) {
        self.borrador = actual.clone();
        self.mensaje = None;
        self.abierta = true;
    }

    /// Dibuja la ventana. Devuelve la configuración nueva cuando el usuario pulsa «Guardar».
    pub fn mostrar(
        &mut self,
        ctx: &egui::Context,
        atajos: &[(&'static str, String)],
    ) -> Option<Resultado> {
        if !self.abierta {
            return None;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.abierta = false;
            return None;
        }

        let mut guardar = false;
        let mut recargar = false;
        let mut cancelar = false;
        let mut abierta = true;
        egui::Window::new("Ajustes")
            .open(&mut abierta)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width(420.0)
            .show(ctx, |ui| {
                egui::Grid::new("ajustes")
                    .num_columns(2)
                    .spacing([16.0, 12.0])
                    .show(ui, |ui| {
                        ui.label("Esquema de colores");
                        egui::ComboBox::from_id_salt("esquema")
                            .selected_text(self.borrador.esquema.clone())
                            .show_ui(ui, |ui| {
                                for nombre in crate::interfaz::tema::nombres_de_esquemas() {
                                    ui.selectable_value(
                                        &mut self.borrador.esquema,
                                        nombre.to_owned(),
                                        nombre,
                                    );
                                }
                            });
                        ui.end_row();

                        ui.label("Tema");
                        ui.add_enabled_ui(self.borrador.esquema == "colmena", |ui| {
                            ui.horizontal(|ui| {
                                for (valor, nombre) in [
                                    (Tema::Sistema, "Sistema"),
                                    (Tema::Oscuro, "Oscuro"),
                                    (Tema::Claro, "Claro"),
                                ] {
                                    ui.selectable_value(&mut self.borrador.tema, valor, nombre);
                                }
                            });
                        });
                        ui.end_row();

                        ui.label("Tamaño de fuente");
                        ui.add(
                            egui::Slider::new(&mut self.borrador.tamano_fuente, 8.0..=48.0)
                                .step_by(1.0),
                        );
                        ui.end_row();

                        ui.label("Cursor");
                        ui.horizontal(|ui| {
                            for (valor, nombre) in [
                                (FormaCursor::Bloque, "Bloque"),
                                (FormaCursor::Barra, "Barra"),
                                (FormaCursor::Subrayado, "Subrayado"),
                            ] {
                                ui.selectable_value(&mut self.borrador.cursor_forma, valor, nombre);
                            }
                            ui.checkbox(&mut self.borrador.cursor_parpadeo, "Parpadeo");
                        });
                        ui.end_row();

                        ui.label("Margen");
                        ui.add(
                            egui::Slider::new(&mut self.borrador.margen, 0.0..=64.0).step_by(2.0),
                        );
                        ui.end_row();

                        ui.label("Interlineado");
                        ui.add(
                            egui::Slider::new(&mut self.borrador.interlineado, 1.0..=2.5)
                                .step_by(0.05),
                        );
                        ui.end_row();

                        ui.label("Pestañas");
                        ui.horizontal(|ui| {
                            ui.selectable_value(
                                &mut self.borrador.ancho_pestanas,
                                AnchoPestanas::Dinamico,
                                "Dinámico",
                            );
                            ui.selectable_value(
                                &mut self.borrador.ancho_pestanas,
                                AnchoPestanas::Fijo,
                                "Fijo",
                            );
                            ui.add_enabled(
                                self.borrador.ancho_pestanas == AnchoPestanas::Fijo,
                                egui::Slider::new(&mut self.borrador.ancho_pestana, 80.0..=400.0)
                                    .step_by(10.0)
                                    .suffix(" px"),
                            );
                        });
                        ui.end_row();

                        ui.label("Editor de rutas");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.borrador.editor)
                                .hint_text("code.cmd -g {archivo}:{linea}")
                                .desired_width(240.0),
                        );
                        ui.end_row();

                        ui.label("Archivo de fuente");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.borrador.fuente)
                                .hint_text("Vacío: fuente incluida")
                                .desired_width(240.0),
                        );
                        ui.end_row();

                        ui.label("Perfil predeterminado");
                        egui::ComboBox::from_id_salt("perfil")
                            .selected_text(self.borrador.perfil_por_defecto().nombre)
                            .show_ui(ui, |ui| {
                                for perfil in self.borrador.perfiles_disponibles() {
                                    ui.selectable_value(
                                        &mut self.borrador.perfil_predeterminado,
                                        perfil.nombre.clone(),
                                        perfil.nombre,
                                    );
                                }
                            });
                        ui.end_row();

                        ui.label("Shell");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.borrador.shell)
                                .hint_text("Vacío: el del sistema")
                                .desired_width(240.0),
                        );
                        ui.end_row();

                        ui.label("Cierre");
                        ui.checkbox(
                            &mut self.borrador.confirmar_cierre,
                            "Confirmar si hay algo en uso",
                        );
                        ui.end_row();

                        ui.label("Integración con el shell");
                        ui.checkbox(
                            &mut self.borrador.integracion_shell,
                            "Mostrar la carpeta actual en la pestaña",
                        );
                        ui.end_row();

                        ui.label("Líneas de historial");
                        ui.add(
                            egui::DragValue::new(&mut self.borrador.lineas_historial)
                                .range(0..=1_000_000)
                                .speed(100),
                        );
                        ui.end_row();
                    });

                ui.add_space(4.0);
                ui.collapsing("Atajos de teclado", |ui| {
                    egui::Grid::new("lista_atajos")
                        .num_columns(2)
                        .spacing([16.0, 4.0])
                        .show(ui, |ui| {
                            for (nombre, atajo) in atajos {
                                ui.label(*nombre);
                                if atajo.is_empty() {
                                    ui.weak("sin asignar");
                                } else {
                                    ui.monospace(atajo);
                                }
                                ui.end_row();
                            }
                        });
                    ui.weak("Se cambian en la sección [atajos] de config.toml.");
                });
                ui.horizontal(|ui| {
                    if ui.button("Abrir config.toml").clicked()
                        && let Err(error) = Configuracion::abrir_en_editor()
                    {
                        self.mensaje = Some(error);
                    }
                    recargar = ui.button("Recargar desde el archivo").clicked();
                });
                ui.add_space(8.0);
                ui.weak("Los perfiles propios se definen en config.toml. El perfil, la integración y el historial se aplican a los paneles nuevos.");
                if let Some(mensaje) = &self.mensaje {
                    ui.colored_label(ui.visuals().error_fg_color, mensaje);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    guardar = ui.button("Guardar").clicked();
                    cancelar = ui.button("Cancelar").clicked();
                });
            });

        if !abierta || cancelar {
            self.abierta = false;
            return None;
        }
        if recargar {
            self.abierta = false;
            return Some(Resultado::Recargar);
        }
        if guardar {
            match self.borrador.guardar() {
                Ok(()) => {
                    self.abierta = false;
                    return Some(Resultado::Guardada(Box::new(self.borrador.clone())));
                }
                Err(error) => self.mensaje = Some(error),
            }
        }
        None
    }
}
