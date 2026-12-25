//! Diálogo de la versión nueva. «Actualizar» la descarga y, si no hay nada en marcha, la instala sin
//! preguntar más; si lo hay, muestra qué se va a detener.

use eframe::egui;

use super::dialogo;
use super::enlaces::{self, Destino};
use crate::actualizaciones::{self, Estado, Version};

/// Lo que se ofrece en la barra de estado, si hay algo.
pub fn aviso() -> Option<String> {
    match actualizaciones::estado() {
        Estado::Disponible(version, _) => Some(format!("Krust {version} disponible")),
        Estado::Descargando(version) => Some(format!("Descargando Krust {version}…")),
        Estado::Lista(version, ..) => Some(format!("Krust {version} lista para instalar")),
        _ => None,
    }
}

/// Lo que lleva hecho el diálogo en una ventana.
#[derive(Default)]
pub struct Actualizar {
    pub abierto: bool,
    /// Se pulsó «Actualizar» y el diálogo siguió abierto: al terminar la descarga se instala.
    pedida: bool,
    /// Lo que se detendría en todas las ventanas. `None` si todavía no se miró.
    en_marcha: Option<Vec<String>>,
}

impl Actualizar {
    pub fn abrir(&mut self) {
        *self = Self {
            abierto: true,
            ..Self::default()
        };
    }

    /// Falta saber qué hay en marcha para decidir si se pregunta.
    pub fn falta_mirar(&self) -> bool {
        self.abierto
            && self.en_marcha.is_none()
            && matches!(actualizaciones::estado(), Estado::Lista(..))
    }

    /// Recibe lo que hay en marcha. Devuelve `true` si ya se puede instalar sin preguntar.
    pub fn mirado(&mut self, en_marcha: Vec<String>) -> bool {
        let instalar = std::mem::take(&mut self.pedida) && en_marcha.is_empty();
        self.en_marcha = Some(en_marcha);
        instalar
    }
}

/// Muestra el diálogo si está abierto. Devuelve `true` si hay que cerrar Krust para instalar.
pub fn mostrar(ctx: &egui::Context, zona: egui::Rect, dialogo: &mut Actualizar) -> bool {
    /// Pestañas con algo en marcha que se nombran.
    const MAX_PESTANAS: usize = 6;
    if !dialogo.abierto {
        return false;
    }
    let estado = actualizaciones::estado();
    let version = match &estado {
        Estado::Disponible(v, _) | Estado::Descargando(v) | Estado::Lista(v, ..) => *v,
        _ => {
            *dialogo = Actualizar::default();
            return false;
        }
    };
    let en_marcha = match (&estado, &dialogo.en_marcha) {
        (Estado::Lista(..), None) => {
            // Lo mira la ventana principal en este mismo cuadro.
            ctx.request_repaint();
            return false;
        }
        (_, en_marcha) => en_marcha.as_deref().unwrap_or_default(),
    };
    let mut instalar = false;
    let mut descargar = false;
    let mut cerrar = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let titulo = match &estado {
        Estado::Lista(..) if !en_marcha.is_empty() => format!("¿Cerrar y actualizar a {version}?"),
        _ => format!("Krust {version}"),
    };
    dialogo::marco(ctx, zona, "actualizar", &titulo, 400.0, |ui| {
        let error = match &estado {
            Estado::Disponible(_, error) => {
                ui.label(format!(
                    "Hay una versión nueva. Tienes la {}.",
                    Version::actual()
                ));
                error.as_ref()
            }
            Estado::Lista(_, _, error) => {
                if en_marcha.is_empty() {
                    ui.label("Ya está descargada. Krust se cerrará y se volverá a abrir.");
                } else {
                    ui.label("Krust se volverá a abrir, pero esto se detendrá:");
                    ui.add_space(4.0);
                    for linea in en_marcha.iter().take(MAX_PESTANAS) {
                        ui.label(linea);
                    }
                    if en_marcha.len() > MAX_PESTANAS {
                        ui.label(format!("Y {} más.", en_marcha.len() - MAX_PESTANAS));
                    }
                }
                error.as_ref()
            }
            _ => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Descargando…");
                });
                ui.weak("Si sigues trabajando, Krust te avisa abajo cuando esté lista.");
                None
            }
        };
        if let Some(error) = error {
            ui.add_space(4.0);
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        dialogo::botones(ui, |ui| {
            match &estado {
                Estado::Disponible(..) if actualizaciones::puede_instalar() => {
                    let boton = dialogo::boton_principal(ui, "Actualizar", false);
                    descargar = ui.add(boton).clicked();
                }
                Estado::Lista(..) => {
                    let detiene = !en_marcha.is_empty();
                    let texto = if detiene {
                        "Cerrar y actualizar"
                    } else {
                        "Reiniciar y actualizar"
                    };
                    let boton = dialogo::boton_principal(ui, texto, detiene);
                    instalar = ui.add(boton).clicked();
                }
                _ => {}
            }
            let descargando = matches!(estado, Estado::Descargando(_));
            let despues = if descargando {
                "Seguir trabajando"
            } else {
                "Ahora no"
            };
            cerrar |= ui.button(despues).clicked();
            if !descargando
                && ui.button("Ver novedades").clicked()
                && let Err(error) = enlaces::abrir(&Destino::Url(version.pagina()), "")
            {
                actualizaciones::anotar_fallo(error);
            }
        });
    });
    if descargar {
        dialogo.pedida = true;
        actualizaciones::descargar(ctx, version);
    }
    if cerrar || instalar {
        *dialogo = Actualizar::default();
    }
    instalar
}
