//! Búsqueda de texto en el historial y la pantalla de un panel (Ctrl+Mayús+F).

use std::time::{Duration, Instant};

use eframe::egui;

use super::tema::Paleta;
use super::vista_terminal::Resaltado;
use crate::terminal::grilla::{Coincidencia, Grilla};

/// Cada cuánto se vuelve a buscar aunque la consulta no cambie (llega salida nueva).
const REFRESCO: Duration = Duration::from_millis(500);

pub struct Busqueda {
    pub consulta: String,
    pub distinguir: bool,
    coincidencias: Vec<Coincidencia>,
    actual: Option<usize>,
    calculada: (String, bool),
    ultimo: Instant,
    enfocar: bool,
}

impl Busqueda {
    pub fn nueva() -> Self {
        Self {
            consulta: String::new(),
            distinguir: false,
            coincidencias: Vec::new(),
            actual: None,
            calculada: (String::new(), false),
            ultimo: Instant::now(),
            enfocar: true,
        }
    }

    /// Vuelve a poner el cursor en el campo de texto (si se pulsa el atajo con la barra abierta).
    pub fn enfocar(&mut self) {
        self.enfocar = true;
    }

    /// Busca de nuevo si cambió la consulta o pasó el tiempo de refresco. Al cambiar la
    /// consulta salta a la coincidencia más reciente, como hacen las demás terminales.
    pub fn refrescar(&mut self, grilla: &mut Grilla) {
        let cambio = self.calculada.0 != self.consulta || self.calculada.1 != self.distinguir;
        if !cambio && self.ultimo.elapsed() < REFRESCO {
            return;
        }
        let previa = self.actual.and_then(|i| self.coincidencias.get(i).copied());
        self.coincidencias = grilla.buscar(&self.consulta, self.distinguir);
        self.calculada = (self.consulta.clone(), self.distinguir);
        self.ultimo = Instant::now();
        if self.coincidencias.is_empty() {
            self.actual = None;
        } else if cambio {
            self.actual = Some(self.coincidencias.len() - 1);
            self.mostrar_actual(grilla);
        } else {
            self.actual = previa
                .and_then(|p| self.coincidencias.iter().position(|c| *c == p))
                .or(Some(self.coincidencias.len() - 1));
        }
    }

    /// Salta a la coincidencia siguiente (`1`) o anterior (`-1`), dando la vuelta al llegar al final.
    pub fn mover(&mut self, paso: isize, grilla: &mut Grilla) {
        let total = self.coincidencias.len() as isize;
        if total == 0 {
            return;
        }
        let actual = self.actual.map_or(total - 1, |i| i as isize);
        self.actual = Some((actual + paso).rem_euclid(total) as usize);
        self.mostrar_actual(grilla);
    }

    fn mostrar_actual(&self, grilla: &mut Grilla) {
        if let Some(c) = self.actual.and_then(|i| self.coincidencias.get(i)) {
            grilla.mostrar_linea(c.linea);
        }
    }

    /// Coincidencias que caen en la pantalla visible, listas para resaltar.
    pub fn visibles(&self, grilla: &Grilla) -> Vec<Resaltado> {
        self.coincidencias
            .iter()
            .enumerate()
            .flat_map(|(i, c)| {
                let columnas = grilla.columnas.max(1);
                let fin = c.columna + c.largo;
                (0..fin.div_ceil(columnas)).filter_map(move |n| {
                    let desde = if n == 0 { c.columna } else { 0 };
                    Some(Resaltado {
                        fila: grilla.fila_visible_de(c.linea + n)?,
                        columna: desde,
                        largo: (fin - n * columnas).min(columnas) - desde,
                        actual: self.actual == Some(i),
                    })
                })
            })
            .collect()
    }

    fn contador(&self) -> String {
        match (self.actual, self.coincidencias.len()) {
            _ if self.consulta.is_empty() => String::new(),
            (_, 0) => "Sin resultados".to_owned(),
            (Some(i), total) => format!("{}/{total}", i + 1),
            (None, total) => format!("{total}"),
        }
    }

    /// Dibuja la barra en la esquina superior derecha del panel. Devuelve `true` si hay que cerrarla.
    #[allow(deprecated)]
    pub fn mostrar(
        &mut self,
        ctx: &egui::Context,
        panel: egui::Rect,
        paleta: &Paleta,
        grilla: &mut Grilla,
    ) -> bool {
        let mut cerrar = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut paso = 0;
        egui::Area::new(egui::Id::new("barra_busqueda"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(panel.right_top() + egui::vec2(-24.0, 8.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let campo = ui.add(
                            egui::TextEdit::singleline(&mut self.consulta)
                                .hint_text("Buscar…")
                                .desired_width(180.0),
                        );
                        if self.enfocar {
                            campo.request_focus();
                            self.enfocar = false;
                        }
                        let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
                        if campo.lost_focus() && enter {
                            paso = if ctx.input(|i| i.modifiers.shift) {
                                -1
                            } else {
                                1
                            };
                            campo.request_focus();
                        }
                        ui.colored_label(paleta.texto_tenue, self.contador());
                        if ui
                            .button(egui_phosphor::regular::CARET_UP)
                            .on_hover_text("Anterior (Mayús+Intro)")
                            .clicked()
                        {
                            paso = -1;
                        }
                        if ui
                            .button(egui_phosphor::regular::CARET_DOWN)
                            .on_hover_text("Siguiente (Intro)")
                            .clicked()
                        {
                            paso = 1;
                        }
                        ui.toggle_value(&mut self.distinguir, "Aa")
                            .on_hover_text("Distinguir mayúsculas");
                        if ui
                            .button(egui_phosphor::regular::X)
                            .on_hover_text("Cerrar (Esc)")
                            .clicked()
                        {
                            cerrar = true;
                        }
                    });
                });
            });
        self.refrescar(grilla);
        if paso != 0 {
            self.mover(paso, grilla);
        }
        cerrar
    }
}
