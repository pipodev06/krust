//! La campana de la barra superior con los últimos avisos, y la franja que enseña sobre la terminal
//! los de riesgo.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use eframe::egui;

use super::arbol_git;
use super::avisos::{self, Pasado};
use super::consulta::Consulta;
use super::tema::Paleta;

/// Cada cuánto se comprueba, con la lista abierta, si los procesos avisados siguen en marcha.
const REVISION: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct ListaDeAvisos {
    /// Aviso desplegado.
    desplegado: Option<u64>,
    /// Hay que abrir la lista en el próximo cuadro.
    abrir: bool,
    /// Procesos avisados que siguen en marcha; `None` mientras no se sabe.
    vivos: Option<HashSet<u32>>,
    consulta: Option<Consulta<HashSet<u32>>>,
    consultado: Option<Instant>,
}

impl ListaDeAvisos {
    /// Abre la lista con ese aviso desplegado.
    pub fn ver(&mut self, ctx: &egui::Context, aviso: u64) {
        self.desplegado = Some(aviso);
        self.abrir = true;
        ctx.request_repaint();
    }

    /// La campana y, si está abierta, su lista. Devuelve la terminal a la que se quiere ir.
    pub fn mostrar(&mut self, ui: &mut egui::Ui, paleta: &Paleta) -> Option<usize> {
        let id = egui::Id::unique("lista_avisos");
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(32.0, 28.0), egui::Sense::CLICK);
        if self.abrir {
            self.abrir = false;
            egui::Popup::open_id(ui.ctx(), id);
        }
        let abierta = egui::Popup::is_id_open(ui.ctx(), id);
        if resp.hovered() || abierta {
            ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
        }
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            egui_phosphor::regular::BELL,
            egui::FontId::proportional(16.0),
            paleta.texto_tenue,
        );
        if avisos::hay_sin_ver() {
            ui.painter().circle_filled(
                rect.center() + egui::vec2(7.0, -7.0),
                3.5,
                paleta.advertencia,
            );
        }
        let menu = egui::Popup::from_toggle_button_response(&resp)
            .id(id)
            .align(egui::RectAlign::BOTTOM_END)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(360.0);
        let destino = menu.show(|ui| self.contenido(ui, paleta));
        if !abierta {
            resp.on_hover_text("Avisos");
        }
        destino.and_then(|d| d.inner)
    }

    fn contenido(&mut self, ui: &mut egui::Ui, paleta: &Paleta) -> Option<usize> {
        ui.set_width(360.0);
        let pasados = avisos::ver_historial();
        self.revisar_procesos(ui.ctx(), &pasados);
        ui.horizontal(|ui| {
            ui.label("Avisos");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !pasados.is_empty() && ui.button("Vaciar").clicked() {
                    avisos::vaciar_historial();
                }
            });
        });
        ui.separator();
        if pasados.is_empty() {
            ui.weak("Sin avisos. Aquí quedan hasta que cierres Krust.");
            return None;
        }
        let mut destino = None;
        egui::ScrollArea::vertical()
            .max_height((ui.ctx().content_rect().height() - 140.0).clamp(120.0, 420.0))
            .show(ui, |ui| {
                for aviso in &pasados {
                    if self.fila(ui, paleta, aviso) {
                        destino = Some(aviso.panel);
                        ui.close();
                    }
                }
            });
        destino
    }

    /// `true` si se pidió ir a su terminal.
    fn fila(&mut self, ui: &mut egui::Ui, paleta: &Paleta, aviso: &Pasado) -> bool {
        let ancho = ui.available_width();
        let desplegado = self.desplegado == Some(aviso.id);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ancho, 42.0), egui::Sense::CLICK);
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() || desplegado {
            ui.painter().rect_filled(rect, 6.0, paleta.superficie_2);
        }
        let (icono, color) = icono_de(aviso, paleta);
        ui.painter().text(
            egui::pos2(rect.min.x + 16.0, rect.center().y),
            egui::Align2::CENTER_CENTER,
            icono,
            egui::FontId::proportional(16.0),
            color,
        );
        let hace = ui.painter().text(
            egui::pos2(rect.max.x - 8.0, rect.min.y + 13.0),
            egui::Align2::RIGHT_CENTER,
            arbol_git::hace(aviso.cuando.elapsed().as_secs()),
            egui::FontId::proportional(11.0),
            paleta.texto_tenue,
        );
        let x = rect.min.x + 32.0;
        let titulo =
            arbol_git::recortado(ui, &aviso.titulo, 13.0, paleta.texto, hace.min.x - 8.0 - x);
        ui.painter()
            .galley(egui::pos2(x, rect.min.y + 5.0), titulo, paleta.texto);
        let debajo = if aviso.riesgo.is_some() {
            &aviso.terminal
        } else {
            &aviso.texto
        };
        let debajo =
            arbol_git::recortado(ui, debajo, 12.0, paleta.texto_tenue, rect.max.x - 8.0 - x);
        ui.painter()
            .galley(egui::pos2(x, rect.min.y + 23.0), debajo, paleta.texto_tenue);
        if resp.clicked() {
            self.desplegado = (!desplegado).then_some(aviso.id);
        }
        desplegado && self.detalle(ui, paleta, aviso)
    }

    fn detalle(&self, ui: &mut egui::Ui, paleta: &Paleta, aviso: &Pasado) -> bool {
        let mut ir = false;
        let margen = egui::Margin {
            left: 32,
            right: 8,
            top: 4,
            bottom: 8,
        };
        egui::Frame::new().inner_margin(margen).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.add(egui::Label::new(&aviso.texto).wrap());
            if let Some(riesgo) = &aviso.riesgo {
                let orden = egui::RichText::new(&riesgo.detalle).monospace().size(12.0);
                ui.add(egui::Label::new(orden).wrap());
                let vivo = self.vivos.as_ref().map(|v| v.contains(&riesgo.pid));
                let (estado, color) = match vivo {
                    Some(true) => ("Sigue en marcha", paleta.advertencia),
                    Some(false) => ("Ya terminó", paleta.texto_tenue),
                    None => ("Comprobando…", paleta.texto_tenue),
                };
                let texto = format!("{estado} · {} · PID {}", riesgo.programa, riesgo.pid);
                let texto = egui::RichText::new(texto).size(12.0).color(color);
                ui.add(egui::Label::new(texto).wrap());
            }
            ui.horizontal(|ui| {
                let boton = egui::Button::new("Ir a la terminal");
                ir = ui
                    .add_enabled(!aviso.sin_terminal, boton)
                    .on_disabled_hover_text("Su terminal ya se cerró")
                    .clicked();
                if ui.button("Copiar").clicked() {
                    ui.ctx().copy_text(aviso.para_copiar());
                }
            });
        });
        ir
    }

    fn revisar_procesos(&mut self, ctx: &egui::Context, pasados: &[Pasado]) {
        if let Some(vivos) = self.consulta.as_mut().and_then(Consulta::tomar) {
            self.consulta = None;
            self.vivos = vivos;
        }
        let procesos: Vec<(u32, String)> = pasados
            .iter()
            .filter_map(|a| a.riesgo.as_ref())
            .map(|r| (r.pid, r.programa.clone()))
            .collect();
        if procesos.is_empty() || self.consulta.is_some() {
            return;
        }
        ctx.request_repaint_after(REVISION);
        if self.consultado.is_none_or(|c| c.elapsed() >= REVISION) {
            self.consultado = Some(Instant::now());
            self.consulta = Some(Consulta::nueva(ctx, move || {
                Some(crate::pty::siguen_en_marcha(&procesos))
            }));
        }
    }
}

fn icono_de(aviso: &Pasado, paleta: &Paleta) -> (&'static str, egui::Color32) {
    if aviso.riesgo.is_some() {
        (egui_phosphor::regular::WARNING, paleta.advertencia)
    } else {
        (egui_phosphor::regular::BELL, paleta.primario)
    }
}

/// Franja con el último aviso de riesgo de esas terminales, hasta que se cierre o se vean sus
/// detalles. Devuelve el aviso del que se piden.
pub fn franja(ui: &mut egui::Ui, paleta: &Paleta, paneles: &[usize]) -> Option<u64> {
    let aviso = avisos::riesgo_pendiente(paneles)?;
    let mut ver = false;
    let marco = egui::Frame::new()
        .fill(paleta.superficie_2)
        .inner_margin(egui::Margin::symmetric(12, 4));
    egui::Panel::top("franja_aviso")
        .frame(marco)
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let cerrar = egui::Button::new(egui_phosphor::regular::X).frame(false);
                if ui.add(cerrar).on_hover_text("Descartar").clicked() {
                    avisos::atender(aviso.id);
                }
                ver = ui.button("Ver detalles").clicked();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let (icono, color) = icono_de(&aviso, paleta);
                    ui.colored_label(color, icono);
                    let detalle = aviso.riesgo.as_ref().map_or("", |r| r.detalle.as_str());
                    let texto = format!("{} · {detalle}", aviso.titulo);
                    ui.add(egui::Label::new(texto).truncate().selectable(false));
                });
            });
        });
    if ver {
        avisos::atender(aviso.id);
    }
    ver.then_some(aviso.id)
}
