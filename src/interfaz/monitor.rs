//! Pestaña con lo que gastan los programas. Solo mide mientras está a la vista.

use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use eframe::egui;

use super::arbol_git::recortado;
use super::botones::Boton;
use super::consulta::Consulta;
use super::dialogo::Dialogo;
use super::tema::{self, Paleta};
use crate::monitor::{self, Muestra, Uso};

const CADA: Duration = Duration::from_secs(2);
/// La primera cifra de procesador necesita dos muestras: la segunda llega antes.
const PRIMERA: Duration = Duration::from_millis(500);
/// Pasado este tiempo sin mirar, se empieza de nuevo.
const VIEJA: Duration = Duration::from_secs(10);
/// Medidas que guardan las gráficas: dos minutos.
const PUNTOS: usize = 60;
/// Con menos alto, la tabla necesita el lugar de las gráficas.
const ALTO_CON_GRAFICAS: f32 = 360.0;

/// Una medida de las gráficas, en porcentaje del equipo: de todo y de lo que abrió Krust.
#[derive(Clone, Copy)]
struct Punto {
    cuando: Instant,
    cpu: [f32; 2],
    memoria: [f32; 2],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Columna {
    Nombre,
    Terminal,
    Pid,
    Cpu,
    Memoria,
}

/// Ejecutable y argumentos.
type Orden = (String, Vec<String>);

pub struct Monitor {
    consulta: Option<Consulta<Muestra>>,
    anterior: Option<Muestra>,
    pedido: Option<Instant>,
    usos: Vec<Uso>,
    historia: VecDeque<Punto>,
    columna: Columna,
    descendente: bool,
    solo_krust: bool,
    filtro: String,
    /// PID e inicio del proceso elegido, y cómo se lanzó.
    elegido: Option<(u32, u64)>,
    orden: Option<Consulta<Orden>>,
    por_detener: Option<Uso>,
    /// Su dato es el error; si se detuvo, no trae nada.
    deteniendo: Option<Consulta<String>>,
    error: Option<String>,
}

impl Default for Monitor {
    fn default() -> Self {
        Self {
            consulta: None,
            anterior: None,
            pedido: None,
            usos: Vec::new(),
            historia: VecDeque::new(),
            columna: Columna::Cpu,
            descendente: true,
            solo_krust: false,
            filtro: String::new(),
            elegido: None,
            orden: None,
            por_detener: None,
            deteniendo: None,
            error: None,
        }
    }
}

enum Fila<'a> {
    Grupo(&'a str, f32, u64),
    Proceso(&'a Uso, &'a str),
}

impl Monitor {
    /// `terminales`: proceso principal y nombre de cada una.
    pub fn mostrar(&mut self, ui: &mut egui::Ui, paleta: &Paleta, terminales: &[(u32, String)]) {
        self.medir(ui.ctx(), terminales);
        let zona = ui.max_rect();
        ui.painter().rect_filled(zona, 0.0, ui.visuals().panel_fill);
        let marco = egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 12));
        marco.show(ui, |ui| {
            let con_graficas = zona.height() >= ALTO_CON_GRAFICAS && !self.historia.is_empty();
            self.cabecera(ui, paleta, con_graficas);
            ui.add_space(8.0);
            if self.usos.is_empty() {
                ui.weak("Midiendo…");
                return;
            }
            let duenos = monitor::duenos(&self.usos, terminales);
            let usos = std::mem::take(&mut self.usos);
            let elegido = usos.iter().find(|u| self.elegido == Some(clave(u)));
            let alto = ui.available_height() - if elegido.is_some() { 72.0 } else { 0.0 };
            let filas = self.filas(&usos, &duenos);
            ui.allocate_ui(egui::vec2(ui.available_width(), alto.max(60.0)), |ui| {
                self.tabla(ui, paleta, &filas);
            });
            if let Some(uso) = elegido {
                self.detalle(ui, paleta, uso);
            }
            self.usos = usos;
        });
        self.confirmar(ui.ctx(), zona);
    }

    fn medir(&mut self, ctx: &egui::Context, terminales: &[(u32, String)]) {
        if let Some(muestra) = self.consulta.as_mut().and_then(Consulta::tomar) {
            self.consulta = None;
            if let Some(muestra) = muestra {
                if let Some(anterior) = &self.anterior {
                    self.usos = muestra.desde(anterior);
                    self.recordar(muestra.memoria, terminales);
                }
                self.anterior = Some(muestra);
            }
        }
        // Al volver después de un rato, lo que se midió ya no vale.
        if self.anterior.as_ref().is_some_and(|m| m.edad() > VIEJA) {
            self.anterior = None;
            self.usos.clear();
            self.historia.clear();
        }
        let espera = if self.usos.is_empty() { PRIMERA } else { CADA };
        let pasado = self.pedido.map_or(espera, |p| p.elapsed());
        if self.consulta.is_none() && pasado >= espera {
            self.pedido = Some(Instant::now());
            self.consulta = Some(Consulta::nueva(ctx, || Some(Muestra::tomar())));
        }
        ctx.request_repaint_after(espera.saturating_sub(pasado).max(PRIMERA / 5));
    }

    /// Agrega la última medida a las gráficas.
    fn recordar(&mut self, memoria: Option<(u64, u64)>, terminales: &[(u32, String)]) {
        let duenos = monitor::duenos(&self.usos, terminales);
        let de_krust = || {
            let suyo = |u: &&Uso| duenos.contains_key(&u.proceso.pid);
            self.usos.iter().filter(suyo)
        };
        let suma = |cpu: f32| cpu.min(100.0);
        let bytes: u64 = de_krust().map(|u| u.proceso.memoria).sum();
        let (usada, total) = memoria.unwrap_or_default();
        let parte = |b: u64| (b as f64 / total.max(1) as f64 * 100.0).min(100.0) as f32;
        let punto = Punto {
            cuando: Instant::now(),
            cpu: [
                suma(self.usos.iter().map(|u| u.cpu).sum()),
                suma(de_krust().map(|u| u.cpu).sum()),
            ],
            memoria: [parte(usada), parte(bytes)],
        };
        if self.historia.len() == PUNTOS {
            self.historia.pop_front();
        }
        self.historia.push_back(punto);
    }

    /// Procesador y memoria de los últimos dos minutos, una al lado de la otra.
    fn graficas(&self, ui: &mut egui::Ui, paleta: &Paleta) {
        let memoria = self.anterior.as_ref().and_then(|m| m.memoria);
        let total = memoria.map_or(0, |(_, total)| total);
        let en_porcentaje = |v: f32| format!("{v:.0} %");
        let en_memoria = |v: f32| en_bytes((f64::from(v) / 100.0 * total as f64) as u64);
        ui.columns(2, |columnas| {
            let cpu = |p: &Punto| p.cpu;
            grafica(
                &mut columnas[0],
                paleta,
                "Procesador",
                &self.historia,
                cpu,
                en_porcentaje,
            );
            if total > 0 {
                let titulo = format!("Memoria ({})", en_bytes(total));
                let memoria = |p: &Punto| p.memoria;
                grafica(
                    &mut columnas[1],
                    paleta,
                    &titulo,
                    &self.historia,
                    memoria,
                    en_memoria,
                );
            }
        });
    }

    fn cabecera(&mut self, ui: &mut egui::Ui, paleta: &Paleta, con_graficas: bool) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Monitor").size(18.0));
            ui.add_space(16.0);
            // Con gráficas, ellas llevan estos datos.
            if !con_graficas {
                let cpu: f32 = self.usos.iter().map(|u| u.cpu).sum();
                let cpu = format!("{:.0} %", cpu.min(100.0));
                dato(ui, paleta, "Procesador", &cpu);
                if let Some((usada, total)) = self.anterior.as_ref().and_then(|m| m.memoria) {
                    let texto = format!("{} de {}", en_bytes(usada), en_bytes(total));
                    dato(ui, paleta, "Memoria", &texto);
                }
            }
            // Si no cabe, ensancharía la cabecera y la tabla se saldría de la ventana.
            if ui.available_width() >= 120.0 {
                dato(ui, paleta, "Procesos", &self.usos.len().to_string());
            }
        });
        ui.add_space(6.0);
        if con_graficas {
            self.graficas(ui, paleta);
            ui.add_space(8.0);
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.solo_krust, false, "Todo el equipo");
            ui.selectable_value(&mut self.solo_krust, true, "Solo en Krust");
            ui.add_space(8.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.filtro)
                    .hint_text("Buscar programa o PID")
                    .desired_width(200.0),
            );
            if let Some(error) = &self.error {
                ui.colored_label(paleta.peligro, error);
            }
        });
    }

    fn filas<'a>(
        &self,
        usos: &'a [Uso],
        duenos: &HashMap<u32, &'a (u32, String)>,
    ) -> Vec<Fila<'a>> {
        let buscado = self.filtro.trim().to_lowercase();
        let dueno = |u: &Uso| duenos.get(&u.proceso.pid).map_or("", |(_, n)| n);
        let mut lista: Vec<&Uso> = usos
            .iter()
            .filter(|u| !self.solo_krust || !dueno(u).is_empty())
            .filter(|u| {
                u.proceso.nombre.to_lowercase().contains(&buscado)
                    || u.proceso.pid.to_string().starts_with(&buscado)
            })
            .collect();
        lista.sort_by(|a, b| {
            let (pa, pb) = (&a.proceso, &b.proceso);
            let nombre = |u: &Uso| u.proceso.nombre.to_lowercase();
            let orden = match self.columna {
                Columna::Nombre => nombre(a).cmp(&nombre(b)),
                Columna::Terminal => dueno(a).cmp(dueno(b)),
                Columna::Pid => pa.pid.cmp(&pb.pid),
                Columna::Cpu => a.cpu.total_cmp(&b.cpu),
                Columna::Memoria => pa.memoria.cmp(&pb.memoria),
            };
            let orden = if self.descendente {
                orden.reverse()
            } else {
                orden
            };
            // Los empates (muchos en 0 %) no deben cambiar de sitio en cada medida.
            orden
                .then(pb.memoria.cmp(&pa.memoria))
                .then(pa.pid.cmp(&pb.pid))
        });
        if !self.solo_krust {
            return lista
                .into_iter()
                .map(|u| Fila::Proceso(u, dueno(u)))
                .collect();
        }
        // Por proceso y no por nombre: dos terminales de la misma carpeta se llaman igual.
        let mut grupos: Vec<(&(u32, String), Vec<&Uso>)> = Vec::new();
        for uso in lista {
            let Some(&terminal) = duenos.get(&uso.proceso.pid) else {
                continue;
            };
            match grupos.iter_mut().find(|(otra, _)| otra.0 == terminal.0) {
                Some((_, suyos)) => suyos.push(uso),
                None => grupos.push((terminal, vec![uso])),
            }
        }
        let mut filas = Vec::new();
        for ((_, nombre), suyos) in grupos {
            let cpu = suyos.iter().map(|u| u.cpu).sum();
            let memoria = suyos.iter().map(|u| u.proceso.memoria).sum();
            filas.push(Fila::Grupo(nombre, cpu, memoria));
            filas.extend(suyos.into_iter().map(|u| Fila::Proceso(u, "")));
        }
        filas
    }

    fn tabla(&mut self, ui: &mut egui::Ui, paleta: &Paleta, filas: &[Fila]) {
        let ancho = ui.available_width() - 12.0;
        // Bordes derechos de las columnas, desde el inicio de la fila.
        let con_terminal = !self.solo_krust && ancho >= 560.0;
        let (memoria, cpu, pid) = (ancho - 8.0, ancho - 108.0, ancho - 188.0);
        let terminal = ancho - 420.0;
        let fin_nombre = if con_terminal { terminal } else { pid - 70.0 };

        let (cabecera, _) = ui.allocate_exact_size(egui::vec2(ancho, 26.0), egui::Sense::hover());
        let mut columnas = vec![
            (Columna::Nombre, "Programa", 0.0, fin_nombre),
            (Columna::Pid, "PID", pid - 60.0, pid),
            (Columna::Cpu, "CPU", cpu - 60.0, cpu),
            (Columna::Memoria, "Memoria", memoria - 80.0, memoria),
        ];
        if con_terminal {
            columnas.push((Columna::Terminal, "Terminal", terminal, pid - 70.0));
        }
        for (columna, texto, desde, hasta) in columnas {
            let rect = egui::Rect::from_min_max(
                cabecera.min + egui::vec2(desde, 0.0),
                egui::pos2(cabecera.min.x + hasta, cabecera.max.y),
            );
            let id = ui.scope_id().with(("columna", texto));
            let resp = ui.interact(rect, id, egui::Sense::CLICK);
            let activa = self.columna == columna;
            let color = if activa || resp.hovered() {
                paleta.texto
            } else {
                paleta.texto_tenue
            };
            let flecha = match (activa, self.descendente) {
                (false, _) => "",
                (true, true) => egui_phosphor::regular::CARET_DOWN,
                (true, false) => egui_phosphor::regular::CARET_UP,
            };
            let texto_a_la_izquierda = matches!(columna, Columna::Nombre | Columna::Terminal);
            let (donde, lado, texto) = if texto_a_la_izquierda {
                let donde = egui::pos2(rect.min.x + 8.0, rect.center().y);
                (
                    donde,
                    egui::Align2::LEFT_CENTER,
                    format!("{texto} {flecha}"),
                )
            } else {
                let donde = egui::pos2(rect.max.x, rect.center().y);
                (
                    donde,
                    egui::Align2::RIGHT_CENTER,
                    format!("{flecha} {texto}"),
                )
            };
            let fuente = tema::letra(ui, 12.0);
            ui.painter().text(donde, lado, texto.trim(), fuente, color);
            if resp.clicked() {
                self.descendente = if activa {
                    !self.descendente
                } else {
                    !texto_a_la_izquierda
                };
                self.columna = columna;
            }
        }
        ui.separator();

        if filas.is_empty() {
            let buscado = self.filtro.trim();
            if buscado.parse::<u32>().is_err() {
                ui.weak("Ningún programa coincide.");
            } else if self.solo_krust {
                ui.weak(format!(
                    "Ningún proceso {buscado} en Krust. Búscalo en «Todo el equipo»."
                ));
            } else {
                ui.weak(format!(
                    "No hay un proceso {buscado} en marcha. Puede que ya terminara."
                ));
            }
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let zona = egui::ScrollArea::vertical().auto_shrink([false, false]);
        let alto = tema::alto_de_fila(ui);
        zona.show_rows(ui, alto, filas.len(), |ui, rango| {
            for fila in &filas[rango] {
                let tam = egui::vec2(ancho, alto);
                let (rect, resp) = ui.allocate_exact_size(tam, egui::Sense::click());
                tema::marcar_foco(ui, &resp);
                let y = rect.center().y;
                let poner = |x: f32, texto: String, color| {
                    let donde = egui::pos2(rect.min.x + x, y);
                    let fuente = tema::letra(ui, 13.0);
                    let lado = egui::Align2::RIGHT_CENTER;
                    ui.painter().text(donde, lado, texto, fuente, color);
                };
                let izquierda = |x: f32, texto: &str, color, hasta: f32| {
                    let texto = recortado(ui, texto, 13.0, color, hasta - x - 8.0);
                    let donde = egui::pos2(rect.min.x + x, y - texto.size().y / 2.0);
                    ui.painter().galley(donde, texto, color);
                };
                match fila {
                    Fila::Grupo(nombre, uso, bytes) => {
                        ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
                        izquierda(8.0, nombre, paleta.primario, fin_nombre);
                        poner(cpu, format!("{uso:.1} %"), paleta.primario);
                        poner(memoria, en_bytes(*bytes), paleta.primario);
                    }
                    Fila::Proceso(uso, dueno) => {
                        let elegido = self.elegido == Some(clave(uso));
                        if elegido || resp.hovered() {
                            let fondo = if elegido {
                                paleta.primario_suave
                            } else {
                                paleta.superficie_2
                            };
                            ui.painter().rect_filled(rect, 4.0, fondo);
                        }
                        let sangria = if self.solo_krust { 24.0 } else { 8.0 };
                        izquierda(sangria, &uso.proceso.nombre, paleta.texto, fin_nombre);
                        if con_terminal {
                            izquierda(terminal + 8.0, dueno, paleta.texto_tenue, pid - 70.0);
                        }
                        poner(pid, uso.proceso.pid.to_string(), paleta.texto_tenue);
                        let color = match uso.cpu {
                            c if c >= 25.0 => paleta.peligro,
                            c if c >= 5.0 => paleta.advertencia,
                            c if c >= 0.05 => paleta.texto,
                            _ => paleta.texto_tenue,
                        };
                        poner(cpu, format!("{:.1} %", uso.cpu), color);
                        poner(memoria, en_bytes(uso.proceso.memoria), paleta.texto);
                        if resp.clicked() {
                            self.error = None;
                            self.elegido = (!elegido).then_some(clave(uso));
                            let pid = uso.proceso.pid;
                            self.orden = (!elegido).then(|| {
                                Consulta::nueva(ui.ctx(), move || {
                                    crate::pty::detalle_de_proceso(pid)
                                })
                            });
                        }
                    }
                }
            }
        });
    }

    /// Cómo se lanzó el proceso elegido, y el botón para detenerlo.
    fn detalle(&mut self, ui: &mut egui::Ui, paleta: &Paleta, uso: &Uso) {
        ui.separator();
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let puede = !monitor::es_intocable(&uso.proceso);
                let boton = Boton::nuevo(egui_phosphor::regular::STOP, "Detener")
                    .puede(puede)
                    .ayuda(if puede {
                        ""
                    } else {
                        "Es del sistema o es el propio Krust"
                    })
                    .mostrar(ui);
                if boton.clicked() {
                    self.por_detener = Some(uso.clone());
                }
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.label(format!("{} · PID {}", uso.proceso.nombre, uso.proceso.pid));
                    let texto = match self.orden.as_mut().and_then(|o| o.revisar()) {
                        None => "Consultando…".to_owned(),
                        Some(None) => "El sistema no deja ver cómo se lanzó.".to_owned(),
                        Some(Some((ruta, argumentos))) if argumentos.is_empty() => ruta.clone(),
                        Some(Some((_, argumentos))) => argumentos.join(" "),
                    };
                    let texto = egui::RichText::new(texto)
                        .size(12.0)
                        .color(paleta.texto_tenue);
                    ui.add(egui::Label::new(texto).truncate());
                });
            });
        });
    }

    fn confirmar(&mut self, ctx: &egui::Context, zona: egui::Rect) {
        if let Some(error) = self.deteniendo.as_mut().and_then(Consulta::tomar) {
            self.deteniendo = None;
            self.error = error;
        }
        let Some(uso) = &self.por_detener else {
            return;
        };
        let titulo = format!("¿Detener {}?", uso.proceso.nombre);
        let dialogo = Dialogo {
            titulo: &titulo,
            aceptar: "Detener",
            peligro: true,
            // Un Intro de más no debe cerrar un programa.
            intro: false,
            ..Default::default()
        };
        let decision = dialogo.mostrar(ctx, zona, |ui| {
            ui.label(format!("PID {}", uso.proceso.pid));
            ui.weak("Se pierde lo que no se haya guardado.");
        });
        if decision == Some(true) {
            let proceso = uso.proceso.clone();
            self.deteniendo = Some(Consulta::nueva(ctx, move || {
                monitor::detener(&proceso).err()
            }));
            self.elegido = None;
        }
        if decision.is_some() {
            self.por_detener = None;
        }
    }
}

fn clave(uso: &Uso) -> (u32, u64) {
    (uso.proceso.pid, uso.proceso.inicio)
}

/// Tarjeta con dos líneas de 0 a 100 %: todo el equipo, en gris, y lo de Krust, en color. Al pasar
/// el puntero muestra los valores de ese momento.
fn grafica(
    ui: &mut egui::Ui,
    paleta: &Paleta,
    titulo: &str,
    historia: &VecDeque<Punto>,
    valor: impl Fn(&Punto) -> [f32; 2],
    escribir: impl Fn(f32) -> String,
) {
    const ALTO: f32 = 56.0;
    let colores = [paleta.texto_tenue, paleta.primario];
    let marco = egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, paleta.borde))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(12, 8));
    marco.show(ui, |ui| {
        let ultima = historia.back().map(&valor).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.colored_label(paleta.texto_tenue, titulo);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // De derecha a izquierda.
                for (n, nombre) in [(1, "Krust"), (0, "Equipo")] {
                    ui.label(format!("{nombre} {}", escribir(ultima[n])));
                    let tam = egui::vec2(8.0, 8.0);
                    let (marca, _) = ui.allocate_exact_size(tam, egui::Sense::hover());
                    ui.painter().circle_filled(marca.center(), 4.0, colores[n]);
                }
            });
        });
        let tam = egui::vec2(ui.available_width(), ALTO);
        let (zona, resp) = ui.allocate_exact_size(tam, egui::Sense::hover());
        let pintor = ui.painter_at(zona.expand(1.0));
        for y in [zona.min.y, zona.center().y, zona.max.y] {
            pintor.hline(zona.x_range(), y, egui::Stroke::new(1.0, paleta.borde));
        }
        // La última medida va a la derecha; lo que falta por medir queda vacío a la izquierda.
        let paso = zona.width() / (PUNTOS - 1) as f32;
        let x = |n: usize| zona.max.x - (historia.len() - 1 - n) as f32 * paso;
        let y = |v: f32| zona.max.y - v / 100.0 * zona.height();
        for (serie, color) in colores.into_iter().enumerate() {
            let puntos = historia.iter().enumerate();
            let linea: Vec<egui::Pos2> = puntos
                .map(|(n, p)| egui::pos2(x(n), y(valor(p)[serie])))
                .collect();
            pintor.line(linea, egui::Stroke::new(2.0, color));
        }
        let Some(puntero) = resp.hover_pos().filter(|_| !historia.is_empty()) else {
            return;
        };
        let atras = ((zona.max.x - puntero.x) / paso).round().max(0.0) as usize;
        let n = (historia.len() - 1).saturating_sub(atras);
        let punto = historia[n];
        let guia = egui::Stroke::new(1.0, paleta.texto_tenue);
        pintor.vline(x(n), zona.y_range(), guia);
        let [equipo, krust] = valor(&punto);
        for (v, color) in [(equipo, colores[0]), (krust, colores[1])] {
            pintor.circle_filled(egui::pos2(x(n), y(v)), 4.0, color);
        }
        resp.on_hover_ui_at_pointer(|ui| {
            ui.label(format!("Hace {} s", punto.cuando.elapsed().as_secs()));
            ui.label(format!("Equipo {}", escribir(equipo)));
            ui.label(format!("Krust {}", escribir(krust)));
        });
    });
}

fn dato(ui: &mut egui::Ui, paleta: &Paleta, nombre: &str, valor: &str) {
    ui.colored_label(paleta.texto_tenue, nombre);
    ui.label(valor);
    ui.add_space(12.0);
}

fn en_bytes(bytes: u64) -> String {
    let mb = bytes as f64 / f64::from(1 << 20);
    match mb.total_cmp(&1024.0) {
        Ordering::Less => format!("{mb:.1} MB"),
        _ => format!("{:.1} GB", mb / 1024.0),
    }
}
