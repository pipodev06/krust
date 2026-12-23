//! Diálogo de la versión nueva: qué hay, descargarla e instalarla.

use eframe::egui;

use super::enlaces::{self, Destino};
use crate::actualizaciones::{self, Estado, Version};

/// Lo que se ofrece en la barra de estado, si hay algo.
pub fn aviso() -> Option<String> {
    match actualizaciones::estado() {
        Estado::Disponible(version, _) => Some(format!("Krust {version} disponible")),
        Estado::Descargando(version) => Some(format!("Descargando Krust {version}…")),
        Estado::Lista(version, _) => Some(format!("Krust {version} lista para instalar")),
        _ => None,
    }
}

/// Muestra el diálogo mientras `abierto`. Devuelve `true` si hay que cerrar Krust para instalar.
pub fn mostrar(ctx: &egui::Context, abierto: &mut bool) -> bool {
    let estado = actualizaciones::estado();
    let version = match &estado {
        Estado::Disponible(v, _) | Estado::Descargando(v) | Estado::Lista(v, _) => *v,
        _ => {
            *abierto = false;
            return false;
        }
    };
    let mut instalar = false;
    let mut cerrar = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    egui::Window::new(format!("Krust {version}"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_max_width(420.0);
            match &estado {
                Estado::Disponible(_, error) => {
                    ui.label(format!(
                        "Hay una versión nueva. Tienes la {}.",
                        Version::actual()
                    ));
                    if let Some(error) = error {
                        ui.add_space(4.0);
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                }
                Estado::Descargando(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Descargando. Puedes seguir trabajando.");
                    });
                }
                _ => {
                    ui.label(
                        "Krust se cerrará para instalarla y se volverá a abrir. Se detendrá todo lo \
                         que esté en marcha en las terminales de todas sus ventanas, también los \
                         agentes.",
                    );
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                match &estado {
                    Estado::Disponible(..)
                        if actualizaciones::puede_instalar()
                            && ui.button("Descargar").clicked() =>
                    {
                        actualizaciones::descargar(ctx, version);
                    }
                    Estado::Lista(..) if ui.button("Instalar y reiniciar").clicked() => {
                        instalar = true;
                    }
                    _ => {}
                }
                if ui.button("Ver novedades").clicked()
                    && let Err(error) = enlaces::abrir(&Destino::Url(version.pagina()), "")
                {
                    actualizaciones::fallo_al_instalar(version, error);
                }
                cerrar |= ui.button("Ahora no").clicked();
            });
        });
    if cerrar || instalar {
        *abierto = false;
    }
    instalar
}
