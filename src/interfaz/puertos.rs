//! Vista «Puertos» del Monitor. No busca nada hasta que se pulsa el botón.

use std::time::Instant;

use eframe::egui;

use super::arbol_git::recortado;
use super::botones::Boton;
use super::consulta::Consulta;
use super::tema::{self, Paleta};
use crate::puertos::{self, Protocolo, Puerto};

#[derive(Default)]
pub struct Puertos {
    consulta: Option<Consulta<Result<Vec<Puerto>, String>>>,
    encontrados: Option<(Instant, Result<Vec<Puerto>, String>)>,
}

/// Proceso que se eligió al hacer clic en su puerto: PID e inicio.
type Elegido = (u32, u64);

impl Puertos {
    pub fn buscar(&mut self, ctx: &egui::Context) {
        if self.consulta.is_none() {
            self.consulta = Some(Consulta::nueva(ctx, || Some(puertos::buscar())));
        }
    }

    /// El botón, y de cuándo es lo que se ve.
    pub fn barra(&mut self, ui: &mut egui::Ui) {
        if let Some(resultado) = self.consulta.as_mut().and_then(Consulta::tomar) {
            self.consulta = None;
            let fallo = || Err("No se pudieron buscar los puertos.".to_owned());
            self.encontrados = Some((Instant::now(), resultado.unwrap_or_else(fallo)));
        }
        let buscando = self.consulta.is_some();
        ui.horizontal(|ui| {
            let icono = egui_phosphor::regular::MAGNIFYING_GLASS;
            let texto = if self.encontrados.is_some() {
                "Volver a buscar"
            } else {
                "Buscar puertos"
            };
            let boton = Boton::nuevo(icono, texto)
                .puede(!buscando)
                .ayuda("Mira qué programas esperan conexiones. No envía nada por la red");
            if boton.mostrar(ui).clicked() {
                self.buscar(ui.ctx());
            }
            let estado = match &self.encontrados {
                _ if buscando => "Buscando…".to_owned(),
                Some((cuando, Ok(lista))) => {
                    let hace = match cuando.elapsed().as_secs() {
                        0..60 => "hace un momento".to_owned(),
                        segundos => format!("hace {} min", segundos / 60),
                    };
                    match lista.len() {
                        1 => format!("1 puerto, {hace}"),
                        n => format!("{n} puertos, {hace}"),
                    }
                }
                _ => String::new(),
            };
            ui.add(egui::Label::new(egui::RichText::new(estado).weak()).truncate());
        });
    }

    /// Devuelve el programa del puerto en el que se hizo clic.
    pub fn tabla(
        &self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        filtro: &str,
        elegido: Option<Elegido>,
    ) -> Option<Elegido> {
        let lista = match &self.encontrados {
            // El avance ya se dice arriba.
            None if self.consulta.is_some() => return None,
            None => {
                ui.weak("Pulsa «Buscar puertos» para ver qué programas esperan conexiones.");
                return None;
            }
            Some((_, Err(error))) => {
                ui.colored_label(paleta.peligro, error);
                return None;
            }
            Some((_, Ok(lista))) => lista,
        };
        let buscado = filtro.trim().to_lowercase();
        let filas: Vec<&Puerto> = lista
            .iter()
            .filter(|p| {
                p.numero.to_string().starts_with(&buscado)
                    || p.proceso.as_ref().is_some_and(|m| {
                        m.nombre.to_lowercase().contains(&buscado)
                            || m.pid.to_string().starts_with(&buscado)
                    })
            })
            .collect();
        let ancho = ui.available_width() - 12.0;
        // Con poco ancho se va antes el PID: sigue en el detalle.
        let con_pid = ancho >= 480.0;
        let (protocolo, alcance, programa) = (72.0, 136.0, 250.0);
        let fin_programa = if con_pid { ancho - 80.0 } else { ancho };

        let (cabecera, _) = ui.allocate_exact_size(egui::vec2(ancho, 26.0), egui::Sense::hover());
        let titulo = |x: f32, lado, texto: &str| {
            let donde = egui::pos2(cabecera.min.x + x, cabecera.center().y);
            let fuente = tema::letra(ui, 12.0);
            ui.painter()
                .text(donde, lado, texto, fuente, paleta.texto_tenue);
        };
        titulo(8.0, egui::Align2::LEFT_CENTER, "Puerto");
        titulo(protocolo, egui::Align2::LEFT_CENTER, "Tipo");
        titulo(alcance, egui::Align2::LEFT_CENTER, "Accesible desde");
        titulo(programa, egui::Align2::LEFT_CENTER, "Programa");
        if con_pid {
            titulo(ancho - 8.0, egui::Align2::RIGHT_CENTER, "PID");
        }
        ui.separator();
        if filas.is_empty() {
            ui.weak(if lista.is_empty() {
                "Ningún programa espera conexiones."
            } else {
                "Ningún puerto coincide."
            });
            return None;
        }

        let mut pulsado = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        let zona = egui::ScrollArea::vertical().auto_shrink([false, false]);
        let alto = tema::alto_de_fila(ui);
        zona.show_rows(ui, alto, filas.len(), |ui, rango| {
            for fila in &filas[rango] {
                let tam = egui::vec2(ancho, alto);
                let sentido = if fila.proceso.is_some() {
                    egui::Sense::click()
                } else {
                    egui::Sense::hover()
                };
                let (rect, resp) = ui.allocate_exact_size(tam, sentido);
                let suyo = fila.proceso.as_ref().map(|m| (m.pid, m.inicio));
                let marcado = suyo.is_some() && suyo == elegido;
                let fondo = if marcado {
                    paleta.primario_suave
                } else if resp.hovered() {
                    paleta.superficie_2
                } else {
                    paleta.fondo
                };
                if marcado || resp.hovered() {
                    ui.painter().rect_filled(rect, 4.0, fondo);
                }
                tema::marcar_foco(ui, &resp);
                let poner = |x: f32, texto: &str, color, hasta: f32| {
                    let texto = recortado(ui, texto, 13.0, color, hasta - x - 8.0);
                    let donde = egui::pos2(rect.min.x + x, rect.center().y - texto.size().y / 2.0);
                    let cortado = texto.elided;
                    ui.painter().galley(donde, texto, color);
                    cortado
                };
                poner(8.0, &fila.numero.to_string(), paleta.texto, protocolo);
                let tipo = match fila.protocolo {
                    Protocolo::Tcp => "TCP",
                    Protocolo::Udp => "UDP",
                };
                poner(protocolo, tipo, paleta.texto_tenue, alcance);
                let (texto, color) = if fila.en_red {
                    ("La red", tema::legible(paleta.advertencia, &[fondo]))
                } else {
                    ("Este equipo", paleta.texto_tenue)
                };
                poner(alcance, texto, color, programa);
                let mut ayuda = Vec::new();
                match &fila.proceso {
                    Some(proceso) => {
                        let cortado = poner(programa, &proceso.nombre, paleta.texto, fin_programa);
                        if cortado {
                            ayuda.push(proceso.nombre.as_str());
                        }
                        if con_pid {
                            ui.painter().text(
                                egui::pos2(rect.min.x + ancho - 8.0, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                proceso.pid.to_string(),
                                tema::letra(ui, 13.0),
                                paleta.texto_tenue,
                            );
                        }
                    }
                    None => {
                        let texto = "El sistema no dice cuál";
                        poner(programa, texto, paleta.texto_tenue, fin_programa);
                    }
                }
                if fila.en_red {
                    ayuda.push("Otros equipos pueden entrar si el firewall lo permite");
                }
                let resp = if ayuda.is_empty() {
                    resp
                } else {
                    resp.on_hover_text(ayuda.join("\n"))
                };
                if resp.clicked() {
                    pulsado = suyo;
                }
            }
        });
        pulsado
    }
}
