//! La campana de la barra superior con los últimos avisos, y la franja que enseña sobre la terminal
//! los de riesgo.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use eframe::egui;
use egui_phosphor::regular as iconos;

use super::arbol_git;
use super::avisos::{self, Pasado};
use super::botones::Boton;
use super::consulta::Consulta;
use super::tema::{self, Paleta};

/// Cada cuánto se comprueba, con la lista abierta, si los procesos avisados siguen en marcha.
const REVISION: Duration = Duration::from_secs(2);
const SIN_AVISOS: &str = "Sin avisos. Aquí quedan hasta que cierres Krust.";

/// Lo que se pide desde la campana.
pub enum Pedido {
    /// Ir a esa terminal.
    Ir(usize),
    /// Ver los avisos en su pestaña.
    Pestana,
}

#[derive(Default)]
pub struct ListaDeAvisos {
    /// Aviso desplegado.
    desplegado: Option<u64>,
    /// Hay que abrir la lista en el próximo cuadro.
    abrir: bool,
    /// Si cada proceso avisado sigue en marcha. Falta el que aún no se consultó.
    vivos: HashMap<u32, bool>,
    consulta: Option<Consulta<HashMap<u32, bool>>>,
    consultado: Option<Instant>,
}

impl ListaDeAvisos {
    /// Abre la lista con ese aviso desplegado.
    pub fn ver(&mut self, ctx: &egui::Context, aviso: u64) {
        self.desplegado = Some(aviso);
        self.abrir = true;
        ctx.request_repaint();
    }

    /// La campana y, si está abierta, su lista.
    pub fn mostrar(&mut self, ui: &mut egui::Ui, paleta: &Paleta) -> Option<Pedido> {
        let id = egui::Id::unique("lista_avisos");
        let alto = ui.spacing().interact_size.y;
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(alto + 4.0, alto), egui::Sense::CLICK);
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
            tema::letra(ui, 16.0),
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

    fn contenido(&mut self, ui: &mut egui::Ui, paleta: &Paleta) -> Option<Pedido> {
        ui.set_width(360.0);
        let mut pedido = None;
        let pasados = avisos::ver_historial(true);
        self.revisar_procesos(ui.ctx(), &pasados);
        ui.horizontal(|ui| {
            ui.label("Avisos");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if Boton::nuevo(iconos::ARROW_SQUARE_OUT, "Abrir en pestaña")
                    .mostrar(ui)
                    .clicked()
                {
                    pedido = Some(Pedido::Pestana);
                    ui.close();
                }
                if !pasados.is_empty()
                    && Boton::nuevo(iconos::TRASH, "Vaciar").mostrar(ui).clicked()
                {
                    avisos::vaciar_historial();
                }
            });
        });
        ui.separator();
        if pasados.is_empty() {
            ui.weak(SIN_AVISOS);
            return pedido;
        }
        // Sin el mínimo, al llegar avisos con el panel ya abierto egui lo deja en 64 px.
        let alto = (ui.ctx().content_rect().height() - 140.0).clamp(90.0, 420.0);
        egui::ScrollArea::vertical()
            .max_height(alto)
            .min_scrolled_height(alto)
            .show(ui, |ui| {
                for aviso in &pasados {
                    if self.fila(ui, paleta, aviso) {
                        pedido = Some(Pedido::Ir(aviso.panel));
                        ui.close();
                    }
                }
            });
        pedido
    }

    /// Los avisos en su propia pestaña: la lista y, al lado si cabe, el detalle del elegido.
    /// Devuelve la terminal a la que se quiere ir.
    pub fn pestana(&mut self, ui: &mut egui::Ui, paleta: &Paleta) -> Option<usize> {
        /// Ancho desde el que caben las dos partes.
        const DOS_PARTES: f32 = 640.0;
        // Abierta en otra pantalla, quizá nadie la mira.
        let delante = ui.input(|i| i.viewport().focused.unwrap_or(true));
        let pasados = avisos::ver_historial(delante);
        // Los de otra ventana no redibujan esta, y «hace 2 min» debe avanzar.
        ui.ctx().request_repaint_after(REVISION);
        self.revisar_procesos(ui.ctx(), &pasados);
        let fondo = ui.visuals().panel_fill;
        ui.painter().rect_filled(ui.max_rect(), 0.0, fondo);
        let mut destino = None;
        let marco = egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 12));
        marco.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Avisos").heading());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !pasados.is_empty()
                        && Boton::nuevo(iconos::TRASH, "Vaciar").mostrar(ui).clicked()
                    {
                        avisos::vaciar_historial();
                    }
                });
            });
            ui.add_space(8.0);
            if pasados.is_empty() {
                ui.weak(SIN_AVISOS);
                return;
            }
            let zona = ui.available_rect_before_wrap();
            let lista = egui::ScrollArea::vertical().auto_shrink([false, false]);
            if zona.width() < DOS_PARTES {
                lista.show(ui, |ui| {
                    for aviso in &pasados {
                        if self.fila(ui, paleta, aviso) {
                            destino = Some(aviso.panel);
                        }
                    }
                });
                return;
            }
            let elegido = pasados
                .iter()
                .find(|a| self.desplegado == Some(a.id))
                .unwrap_or(&pasados[0]);
            // Si llega otro, el que se está leyendo no cambia.
            self.desplegado = Some(elegido.id);
            let corte = zona.min.x + (zona.width() * 0.4).clamp(280.0, 440.0);
            let izquierda = zona.with_max_x(corte - 12.0);
            ui.scope_builder(egui::UiBuilder::new().max_rect(izquierda), |ui| {
                lista.id_salt("lista").show(ui, |ui| {
                    for aviso in &pasados {
                        if renglon(ui, paleta, aviso, aviso.id == elegido.id).clicked() {
                            self.desplegado = Some(aviso.id);
                        }
                    }
                });
            });
            let borde = ui.visuals().widgets.noninteractive.bg_stroke;
            ui.painter().vline(corte, zona.y_range(), borde);
            let derecha = zona.with_min_x(corte + 16.0);
            ui.scope_builder(egui::UiBuilder::new().max_rect(derecha), |ui| {
                let detalle = egui::ScrollArea::vertical().auto_shrink([false, false]);
                detalle.id_salt(("detalle", elegido.id)).show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&elegido.titulo).size(15.0 * tema::escala(ui)),
                        )
                        .wrap(),
                    );
                    let hace = arbol_git::hace(elegido.cuando.elapsed().as_secs());
                    ui.weak(if elegido.terminal.is_empty() {
                        hace
                    } else {
                        format!("{} · {hace}", elegido.terminal)
                    });
                    ui.add_space(8.0);
                    if self.detalle(ui, paleta, elegido) {
                        destino = Some(elegido.panel);
                    }
                });
            });
        });
        destino
    }

    /// `true` si se pidió ir a su terminal.
    fn fila(&mut self, ui: &mut egui::Ui, paleta: &Paleta, aviso: &Pasado) -> bool {
        let desplegado = self.desplegado == Some(aviso.id);
        if renglon(ui, paleta, aviso, desplegado).clicked() {
            self.desplegado = (!desplegado).then_some(aviso.id);
        }
        let margen = egui::Margin {
            left: 32,
            right: 8,
            top: 4,
            bottom: 8,
        };
        desplegado
            && egui::Frame::new()
                .inner_margin(margen)
                .show(ui, |ui| self.detalle(ui, paleta, aviso))
                .inner
    }

    fn detalle(&self, ui: &mut egui::Ui, paleta: &Paleta, aviso: &Pasado) -> bool {
        let mut ir = false;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.add(egui::Label::new(&aviso.texto).wrap());
            if let Some(riesgo) = &aviso.riesgo {
                let orden = egui::RichText::new(&riesgo.detalle)
                    .monospace()
                    .size(12.0 * tema::escala(ui));
                ui.add(egui::Label::new(orden).wrap());
                let vivo = self.vivos.get(&riesgo.pid);
                let (estado, color) = match vivo {
                    Some(true) => ("Sigue en marcha", paleta.advertencia),
                    Some(false) => ("Ya terminó", paleta.texto_tenue),
                    None => ("Comprobando…", paleta.texto_tenue),
                };
                let texto = format!("{estado} · {} · PID {}", riesgo.programa, riesgo.pid);
                let texto = egui::RichText::new(texto)
                    .size(12.0 * tema::escala(ui))
                    .color(color);
                ui.add(egui::Label::new(texto).wrap());
            }
            ui.horizontal(|ui| {
                let cerrada = "Su terminal ya se cerró";
                ir = Boton::nuevo(iconos::TERMINAL_WINDOW, "Ir a la terminal")
                    .puede(!aviso.sin_terminal)
                    .ayuda(if aviso.sin_terminal { cerrada } else { "" })
                    .mostrar(ui)
                    .clicked();
                // Los demás solo dicen que algo terminó: no hay nada útil que copiar.
                if aviso.riesgo.is_some()
                    && Boton::nuevo(iconos::COPY, "Copiar").mostrar(ui).clicked()
                {
                    ui.ctx().copy_text(aviso.para_copiar());
                }
            });
        });
        ir
    }

    fn revisar_procesos(&mut self, ctx: &egui::Context, pasados: &[Pasado]) {
        if let Some(vivos) = self.consulta.as_mut().and_then(Consulta::tomar) {
            self.consulta = None;
            self.vivos = vivos.unwrap_or_default();
        }
        let procesos: Vec<(u32, String)> = pasados
            .iter()
            .filter_map(|a| a.riesgo.as_ref())
            .map(|r| (r.pid, r.proceso.clone()))
            .collect();
        if procesos.is_empty() || self.consulta.is_some() {
            return;
        }
        ctx.request_repaint_after(REVISION);
        if self.consultado.is_none_or(|c| c.elapsed() >= REVISION) {
            self.consultado = Some(Instant::now());
            self.consulta = Some(Consulta::nueva(ctx, move || {
                crate::pty::siguen_en_marcha(&procesos)
            }));
        }
    }
}

/// Un aviso de la lista: icono, título, hace cuánto y, debajo, de qué se trata.
fn renglon(ui: &mut egui::Ui, paleta: &Paleta, aviso: &Pasado, elegido: bool) -> egui::Response {
    let ancho = ui.available_width();
    let f = tema::escala(ui);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ancho, 42.0 * f), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() || elegido {
        ui.painter().rect_filled(rect, 6.0, paleta.superficie_2);
    }
    tema::marcar_foco(ui, &resp);
    let (icono, color) = icono_de(aviso, paleta);
    ui.painter().text(
        egui::pos2(rect.min.x + 16.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        icono,
        tema::letra(ui, 16.0),
        color,
    );
    let hace = ui.painter().text(
        egui::pos2(rect.max.x - 8.0, rect.min.y + 13.0 * f),
        egui::Align2::RIGHT_CENTER,
        arbol_git::hace(aviso.cuando.elapsed().as_secs()),
        tema::letra(ui, 11.0),
        paleta.texto_tenue,
    );
    let x = rect.min.x + 32.0;
    let titulo = arbol_git::recortado(ui, &aviso.titulo, 13.0, paleta.texto, hace.min.x - 8.0 - x);
    ui.painter()
        .galley(egui::pos2(x, rect.min.y + 5.0 * f), titulo, paleta.texto);
    let debajo = if aviso.riesgo.is_some() {
        &aviso.terminal
    } else {
        &aviso.texto
    };
    let debajo = arbol_git::recortado(ui, debajo, 12.0, paleta.texto_tenue, rect.max.x - 8.0 - x);
    ui.painter().galley(
        egui::pos2(x, rect.min.y + 23.0 * f),
        debajo,
        paleta.texto_tenue,
    );
    resp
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
                let cerrar = Boton::nuevo(iconos::X, "Descartar").angosto(true);
                if cerrar.mostrar(ui).clicked() {
                    avisos::atender(aviso.id);
                }
                ver = Boton::nuevo(iconos::INFO, "Ver detalles")
                    .mostrar(ui)
                    .clicked();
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
