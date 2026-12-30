//! Diálogo para traer las conexiones guardadas en PuTTY y MobaXterm.

use std::path::Path;

use eframe::egui;
use egui_phosphor::regular as iconos;

use super::botones::Boton;
use super::dialogo;
use super::tema;
use crate::configuracion::Configuracion;
use crate::configuracion::importar::{self, Encontrada, Lectura, Que};

struct Fila {
    elegida: bool,
    ya_esta: bool,
    encontrada: Encontrada,
}

struct Grupo {
    origen: String,
    omitidas: usize,
    filas: Vec<Fila>,
}

pub struct Dialogo {
    grupos: Vec<Grupo>,
    ruta: String,
    error: Option<String>,
}

pub enum Resultado {
    Abierto,
    Cerrar,
    Importar(Vec<Que>),
}

fn grupo_de(lectura: Lectura, configuracion: &Configuracion) -> Grupo {
    let mut vistas: Vec<Que> = Vec::new();
    let filas = lectura.encontradas.into_iter().map(|encontrada| {
        let ya_esta = encontrada.que.ya_esta(configuracion);
        // La misma sesión en dos carpetas de MobaXterm es una sola.
        let repetida = vistas.contains(&encontrada.que);
        vistas.push(encontrada.que.clone());
        Fila {
            elegida: !ya_esta && !repetida,
            ya_esta,
            encontrada,
        }
    });
    Grupo {
        filas: filas.collect(),
        origen: lectura.origen,
        omitidas: lectura.omitidas,
    }
}

impl Dialogo {
    pub fn nuevo(configuracion: &Configuracion) -> Self {
        let lecturas = importar::buscar().into_iter();
        Self {
            grupos: lecturas.map(|l| grupo_de(l, configuracion)).collect(),
            ruta: String::new(),
            error: None,
        }
    }

    fn leer(&mut self, configuracion: &Configuracion) {
        let ruta = self.ruta.trim().trim_matches('"').to_owned();
        match importar::leer_archivo(Path::new(&ruta)) {
            Ok(lectura) => {
                self.grupos.retain(|g| g.origen != lectura.origen);
                self.grupos.insert(0, grupo_de(lectura, configuracion));
                self.ruta.clear();
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub fn mostrar(
        &mut self,
        ctx: &egui::Context,
        zona: egui::Rect,
        configuracion: &Configuracion,
    ) -> Resultado {
        let filas = || self.grupos.iter().flat_map(|g| &g.filas);
        let elegidas = filas().filter(|f| f.elegida).count();
        let aceptar = match elegidas {
            0 => "Importar".to_owned(),
            n => format!("Importar {n}"),
        };
        let dialogo = dialogo::Dialogo {
            titulo: "Importar de PuTTY o MobaXterm",
            aceptar: &aceptar,
            listo: elegidas > 0,
            // En el campo de la ruta, Intro la lee.
            intro: false,
            ancho: 560.0,
            ..Default::default()
        };
        let mut leer = false;
        let decision = dialogo.mostrar(ctx, zona, |ui| {
            ui.add_space(4.0);
            ui.weak("Se traen nombre, servidor, puerto y carpeta. Las contraseñas no se leen.");
            ui.add_space(8.0);
            if self.grupos.is_empty() {
                ui.label("No se encontraron sesiones de PuTTY ni de MobaXterm en este equipo.");
            }
            egui::ScrollArea::vertical()
                .max_height((zona.height() - 280.0).clamp(80.0, 360.0))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    for (n, grupo) in self.grupos.iter_mut().enumerate() {
                        ui.push_id(n, |ui| mostrar_grupo(ui, grupo));
                        ui.add_space(8.0);
                    }
                });
            ui.add_space(4.0);
            ui.label("Otro archivo");
            ui.horizontal(|ui| {
                let campo = ui.add(
                    tema::campo(&mut self.ruta)
                        .hint_text("MobaXterm.ini, .mxtsessions o .reg de PuTTY")
                        .desired_width((ui.available_width() - 90.0).max(120.0)),
                );
                let intro = campo.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let hay = !self.ruta.trim().is_empty();
                let boton = Boton::nuevo(iconos::FOLDER_OPEN, "Leer").puede(hay);
                leer = boton.mostrar(ui).clicked() || intro && hay;
            });
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        });
        if leer {
            self.leer(configuracion);
            return Resultado::Abierto;
        }
        match decision {
            None => Resultado::Abierto,
            Some(false) => Resultado::Cerrar,
            Some(true) => {
                let filas = self.grupos.drain(..).flat_map(|g| g.filas);
                let elegidas = filas.filter(|f| f.elegida).map(|f| f.encontrada.que);
                Resultado::Importar(elegidas.collect())
            }
        }
    }
}

fn mostrar_grupo(ui: &mut egui::Ui, grupo: &mut Grupo) {
    ui.horizontal(|ui| {
        ui.strong(&grupo.origen);
        if grupo.filas.len() > 1 {
            let mut todas = grupo.filas.iter().all(|f| f.elegida);
            if ui.checkbox(&mut todas, "Todas").changed() {
                for fila in &mut grupo.filas {
                    fila.elegida = todas;
                }
            }
        }
    });
    for fila in &mut grupo.filas {
        let que = &fila.encontrada.que;
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut fila.elegida, que.nombre());
            let mut detalle = que.resumen();
            if let Que::Servidor(s) = que
                && !s.grupo.is_empty()
            {
                detalle += &format!(" · {}", s.grupo);
            }
            if fila.ya_esta {
                detalle += " · ya la tienes";
            }
            ui.weak(detalle);
        });
        for nota in &fila.encontrada.notas {
            ui.indent("nota", |ui| {
                let paleta = tema::paleta_actual(ui.ctx());
                let texto = egui::RichText::new(*nota).color(paleta.advertencia).small();
                ui.add(egui::Label::new(texto).wrap());
            });
        }
    }
    if grupo.filas.is_empty() {
        ui.weak("Sin conexiones que Krust pueda abrir.");
    }
    match grupo.omitidas {
        0 => {}
        1 => {
            ui.weak("1 sesión no se importa: no es SSH, telnet ni serie, o le faltan datos.");
        }
        n => {
            ui.weak(format!(
                "{n} sesiones no se importan: no son SSH, telnet ni serie, o les faltan datos."
            ));
        }
    }
}
