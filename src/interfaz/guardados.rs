//! Diálogo de los comandos guardados: usarlos, agregarlos, cambiarlos y quitarlos.

use eframe::egui;
use egui_phosphor::regular as iconos;

use super::arbol_git::recortado;
use super::botones::Boton;
use super::dialogo;
use super::tema;
use crate::guardados::{self, Guardado};
use crate::proyectos::limpiar_nombre;

enum Vista {
    Lista,
    Editar {
        /// Con qué nombre estaba; vacío, es nuevo.
        anterior: Option<String>,
        borrador: Guardado,
        error: Option<String>,
    },
    Quitar(String),
}

pub struct Dialogo {
    comandos: Vec<Guardado>,
    vista: Vista,
}

pub enum Resultado {
    Abierto,
    Cerrar,
    Usar(Guardado),
    Fallo(String),
}

/// La primera línea, y si hay más.
pub fn resumen(comando: &str) -> String {
    let mut lineas = comando.lines();
    let primera = lineas.next().unwrap_or_default().trim();
    if lineas.next().is_some() {
        format!("{primera} …")
    } else {
        primera.to_owned()
    }
}

impl Dialogo {
    pub fn nuevo(comandos: Vec<Guardado>) -> Self {
        // Sin ninguno, lo único que se puede hacer es agregar el primero.
        let vista = if comandos.is_empty() {
            Self::formulario(None)
        } else {
            Vista::Lista
        };
        Self { comandos, vista }
    }

    fn formulario(que: Option<&Guardado>) -> Vista {
        Vista::Editar {
            anterior: que.map(|g| g.nombre.clone()),
            borrador: que.cloned().unwrap_or_default(),
            error: None,
        }
    }

    pub fn mostrar(&mut self, ctx: &egui::Context, zona: egui::Rect) -> Resultado {
        match &self.vista {
            Vista::Lista => self.mostrar_lista(ctx, zona),
            Vista::Editar { .. } => self.mostrar_formulario(ctx, zona),
            Vista::Quitar(nombre) => {
                let nombre = nombre.clone();
                let titulo = format!("¿Quitar «{nombre}»?");
                let dialogo = dialogo::Dialogo {
                    titulo: &titulo,
                    aceptar: "Quitar",
                    peligro: true,
                    ..Default::default()
                };
                match dialogo.mostrar(ctx, zona, |_| {}) {
                    None => {}
                    Some(false) => self.vista = Vista::Lista,
                    Some(true) => match guardados::quitar(&nombre) {
                        Ok(comandos) => {
                            self.comandos = comandos;
                            self.vista = Vista::Lista;
                        }
                        Err(error) => return Resultado::Fallo(error),
                    },
                }
                Resultado::Abierto
            }
        }
    }

    fn mostrar_lista(&mut self, ctx: &egui::Context, zona: egui::Rect) -> Resultado {
        let mut resultado = Resultado::Abierto;
        let mut vista = None;
        let comandos = &self.comandos;
        dialogo::marco(ctx, zona, "comandos", "Comandos guardados", 560.0, |ui| {
            ui.add_space(4.0);
            if comandos.is_empty() {
                ui.weak("Todavía no guardas ninguno.");
            } else {
                ui.weak("También salen en el buscador general.");
            }
            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .max_height((zona.height() - 200.0).clamp(80.0, 380.0))
                .show(ui, |ui| {
                    for guardado in comandos {
                        ui.push_id(&guardado.nombre, |ui| {
                            fila(ui, guardado, &mut resultado, &mut vista);
                        });
                    }
                });
            dialogo::botones(ui, |ui| {
                let cerrar = ui.button("Cerrar");
                if cerrar.clicked() {
                    resultado = Resultado::Cerrar;
                }
                if Boton::nuevo(iconos::PLUS, "Agregar comando")
                    .mostrar(ui)
                    .clicked()
                {
                    vista = Some(Self::formulario(None));
                }
                dialogo::enfocar_boton(&cerrar);
            });
        });
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            return Resultado::Cerrar;
        }
        if let Some(vista) = vista {
            self.vista = vista;
        }
        resultado
    }

    fn mostrar_formulario(&mut self, ctx: &egui::Context, zona: egui::Rect) -> Resultado {
        let hay_lista = !self.comandos.is_empty();
        let Vista::Editar {
            anterior,
            borrador,
            error,
        } = &mut self.vista
        else {
            return Resultado::Cerrar;
        };
        let nombre = limpiar_nombre(&borrador.nombre);
        let dialogo = dialogo::Dialogo {
            titulo: if anterior.is_some() {
                "Editar comando"
            } else {
                "Agregar comando"
            },
            clave: "comando",
            aceptar: "Guardar",
            listo: !nombre.is_empty() && !borrador.comando.trim().is_empty(),
            // Intro escribe otra línea en el comando.
            intro: false,
            ancho: 480.0,
            ..Default::default()
        };
        let decision = dialogo.mostrar(ctx, zona, |ui| {
            ui.add_space(4.0);
            ui.label("Nombre");
            let campo = ui.add(
                tema::campo(&mut borrador.nombre)
                    .hint_text("Registros del servidor web")
                    .desired_width(f32::INFINITY),
            );
            tema::enfocar_al_abrir(ui, &campo, &borrador.nombre);
            ui.add_space(8.0);
            ui.label("Comando");
            egui::ScrollArea::vertical()
                .max_height((zona.height() - 340.0).clamp(60.0, 220.0))
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut borrador.comando)
                            .hint_text("docker logs -f --tail 100 web")
                            .font(egui::TextStyle::Monospace)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                });
            ui.add_space(8.0);
            ui.checkbox(&mut borrador.ejecutar, "Pulsar Intro después de escribirlo");
            if borrador.comando.trim().contains('\n') {
                ui.weak("Con varias líneas, algunas terminales, como cmd, ejecutan cada una al recibirla.");
            }
            ui.weak("Se guardan sin cifrar: no escribas contraseñas.");
            if let Some(error) = error {
                ui.colored_label(ui.visuals().error_fg_color, error.as_str());
            }
        });
        match decision {
            None => {}
            Some(false) if hay_lista => self.vista = Vista::Lista,
            Some(false) => return Resultado::Cerrar,
            Some(true) => {
                let nuevo = Guardado {
                    nombre,
                    comando: borrador.comando.trim().to_owned(),
                    ejecutar: borrador.ejecutar,
                };
                match guardados::guardar(anterior.as_deref(), nuevo) {
                    Ok(comandos) => {
                        self.comandos = comandos;
                        self.vista = Vista::Lista;
                    }
                    Err(e) => *error = Some(e),
                }
            }
        }
        Resultado::Abierto
    }
}

fn fila(
    ui: &mut egui::Ui,
    guardado: &Guardado,
    resultado: &mut Resultado,
    vista: &mut Option<Vista>,
) {
    ui.horizontal(|ui| {
        let botones = egui::Layout::right_to_left(egui::Align::Center);
        ui.with_layout(botones, |ui| {
            let angosto = |icono, texto| Boton::nuevo(icono, texto).angosto(true);
            if angosto(iconos::TRASH, "Quitar").mostrar(ui).clicked() {
                *vista = Some(Vista::Quitar(guardado.nombre.clone()));
            }
            if angosto(iconos::PENCIL_SIMPLE, "Editar")
                .mostrar(ui)
                .clicked()
            {
                *vista = Some(Dialogo::formulario(Some(guardado)));
            }
            let ayuda = if guardado.ejecutar {
                "Lo escribe en la terminal y pulsa Intro"
            } else {
                "Lo escribe en la terminal, sin pulsar Intro"
            };
            if Boton::nuevo(iconos::TERMINAL, "Usar")
                .ayuda(ayuda)
                .mostrar(ui)
                .clicked()
            {
                *resultado = Resultado::Usar(guardado.clone());
            }
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let libre = ui.available_width() - 8.0;
                let paleta = tema::paleta_actual(ui.ctx());
                for (texto, tamano, color) in [
                    (guardado.nombre.clone(), 13.0, paleta.texto),
                    (resumen(&guardado.comando), 12.0, paleta.texto_tenue),
                ] {
                    let galeria = recortado(ui, &texto, tamano, color, libre);
                    ui.add(egui::Label::new(galeria).selectable(false))
                        .on_hover_text(&guardado.comando);
                }
            });
        });
    });
    ui.add_space(4.0);
}
