//! Pestaña con lo que gastan los programas. Solo mide mientras está a la vista.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use eframe::egui;

use super::arbol_git::recortado;
use super::botones::Boton;
use super::consulta::Consulta;
use super::dialogo::Dialogo;
use super::puertos::Puertos;
use super::tema::{self, Paleta};
use crate::configuracion::Indicadores;
use crate::monitor::{self, Fallo, Medido, Muestra, Uso};

const CADA: Duration = Duration::from_secs(2);
/// La primera cifra de procesador necesita dos muestras: la segunda llega antes.
const PRIMERA: Duration = Duration::from_millis(500);
/// Pasado este tiempo sin mirar, se empieza de nuevo.
const VIEJA: Duration = Duration::from_secs(10);
/// Con menos alto, la tabla necesita el lugar de los indicadores.
const ALTO_CON_INDICADORES: f32 = 360.0;

/// La última medida, en porcentaje del equipo: de todo y de lo que abrió Krust.
#[derive(Clone, Copy)]
struct Punto {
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Vista {
    Equipo,
    Krust,
    Puertos,
}

/// Ejecutable y argumentos.
type Orden = (String, Vec<String>);

pub struct Monitor {
    consulta: Option<Consulta<Muestra>>,
    anterior: Option<Muestra>,
    pedido: Option<Instant>,
    usos: Vec<Uso>,
    ahora: Option<Punto>,
    columna: Columna,
    descendente: bool,
    vista: Vista,
    puertos: Puertos,
    filtro: String,
    /// PID e inicio del proceso elegido, y cómo se lanzó.
    elegido: Option<(u32, u64)>,
    orden: Option<Consulta<Orden>>,
    por_detener: Option<Uso>,
    /// Su dato es el fallo; si se detuvo, no trae nada.
    deteniendo: Option<Consulta<(Medido, Fallo)>>,
    /// El proceso que no se pudo detener y por qué.
    error: Option<(Medido, Fallo)>,
}

impl Default for Monitor {
    fn default() -> Self {
        Self {
            consulta: None,
            anterior: None,
            pedido: None,
            usos: Vec::new(),
            ahora: None,
            columna: Columna::Cpu,
            descendente: true,
            vista: Vista::Equipo,
            puertos: Puertos::default(),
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
    fn solo_krust(&self) -> bool {
        self.vista == Vista::Krust
    }

    pub fn ver_puertos(&mut self) {
        self.vista = Vista::Puertos;
        self.elegido = None;
    }

    /// `terminales`: proceso principal y nombre de cada una.
    pub fn mostrar(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        terminales: &[(u32, String)],
        diseno: Indicadores,
    ) {
        self.medir(ui.ctx(), terminales);
        let zona = ui.max_rect();
        ui.painter().rect_filled(zona, 0.0, ui.visuals().panel_fill);
        let marco = egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 12));
        marco.show(ui, |ui| {
            let caben = zona.height() >= ALTO_CON_INDICADORES && self.ahora.is_some();
            self.cabecera(ui, paleta, caben.then_some(diseno));
            ui.add_space(8.0);
            if self.usos.is_empty() {
                ui.weak("Midiendo…");
                return;
            }
            let duenos = monitor::duenos(&self.usos, terminales);
            let usos = std::mem::take(&mut self.usos);
            let elegido = usos.iter().find(|u| self.elegido == Some(clave(u)));
            let alto = ui.available_height() - if elegido.is_some() { 72.0 } else { 0.0 };
            ui.allocate_ui(egui::vec2(ui.available_width(), alto.max(60.0)), |ui| {
                if self.vista == Vista::Puertos {
                    let elegido = self.elegido;
                    let pulsado = self.puertos.tabla(ui, paleta, &self.filtro, elegido);
                    if let Some(proceso) = pulsado {
                        self.elegir(ui.ctx(), proceso);
                    }
                } else {
                    let filas = self.filas(&usos, &duenos);
                    self.tabla(ui, paleta, &filas);
                }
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
            self.ahora = None;
        }
        let espera = if self.usos.is_empty() { PRIMERA } else { CADA };
        let pasado = self.pedido.map_or(espera, |p| p.elapsed());
        if self.consulta.is_none() && pasado >= espera {
            self.pedido = Some(Instant::now());
            self.consulta = Some(Consulta::nueva(ctx, || Some(Muestra::tomar())));
        }
        ctx.request_repaint_after(espera.saturating_sub(pasado).max(PRIMERA / 5));
    }

    /// Guarda la última medida para los indicadores.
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
            cpu: [
                suma(self.usos.iter().map(|u| u.cpu).sum()),
                suma(de_krust().map(|u| u.cpu).sum()),
            ],
            memoria: [parte(usada), parte(bytes)],
        };
        self.ahora = Some(punto);
    }

    /// Procesador y memoria del equipo, uno al lado del otro.
    fn indicadores(&self, ui: &mut egui::Ui, paleta: &Paleta, diseno: Indicadores) {
        let Some(ahora) = &self.ahora else {
            return;
        };
        let memoria = self.anterior.as_ref().and_then(|m| m.memoria);
        ui.columns(2, |columnas| {
            let [equipo, krust] = ahora.cpu;
            let detalle = [format!("Krust {krust:.0} %")];
            let cpu = Medida {
                titulo: "Procesador",
                valor: equipo,
                limites: [60.0, 85.0],
                detalle: &detalle,
            };
            indicador(&mut columnas[0], paleta, diseno, &cpu);
            if let Some((usada, total)) = memoria {
                let [equipo, krust] = ahora.memoria;
                let krust = (f64::from(krust) / 100.0 * total as f64) as u64;
                let detalle = [
                    format!("{} de {}", en_bytes(usada), en_bytes(total)),
                    format!("Krust {}", en_bytes(krust)),
                ];
                let memoria = Medida {
                    titulo: "Memoria",
                    valor: equipo,
                    limites: [75.0, 90.0],
                    detalle: &detalle,
                };
                indicador(&mut columnas[1], paleta, diseno, &memoria);
            }
        });
    }

    fn cabecera(&mut self, ui: &mut egui::Ui, paleta: &Paleta, diseno: Option<Indicadores>) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Monitor").heading());
            ui.add_space(16.0);
            // Con los indicadores, ellos llevan estos datos.
            if diseno.is_none() {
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
        if let Some(diseno) = diseno {
            self.indicadores(ui, paleta, diseno);
            ui.add_space(8.0);
        }
        ui.horizontal(|ui| {
            for (vista, texto) in [
                (Vista::Equipo, "Todo el equipo"),
                (Vista::Krust, "Solo en Krust"),
                (Vista::Puertos, "Puertos"),
            ] {
                if ui.selectable_value(&mut self.vista, vista, texto).changed() {
                    self.elegido = None;
                }
            }
            ui.add_space(8.0);
            ui.add(
                tema::campo(&mut self.filtro)
                    .hint_text(if self.vista == Vista::Puertos {
                        "Buscar puerto o programa"
                    } else {
                        "Buscar programa o PID"
                    })
                    .desired_width(200.0),
            );
        });
        if self.vista == Vista::Puertos {
            ui.add_space(4.0);
            self.puertos.barra(ui);
        }
        self.fallo_al_detener(ui, paleta);
    }

    /// Por qué no se detuvo el último, y el botón para intentarlo como administrador.
    fn fallo_al_detener(&mut self, ui: &mut egui::Ui, paleta: &Paleta) {
        if self.deteniendo.is_some() {
            ui.weak("Deteniendo…");
            return;
        }
        let Some((proceso, fallo)) = &self.error else {
            return;
        };
        let mut reintentar = false;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(paleta.peligro, &fallo.texto);
            if cfg!(windows) && fallo.por_permiso {
                let icono = egui_phosphor::regular::SHIELD;
                reintentar = Boton::nuevo(icono, "Detener como administrador")
                    .ayuda("Windows pedirá permiso solo para detener este programa")
                    .mostrar(ui)
                    .clicked();
            }
        });
        if reintentar {
            let proceso = proceso.clone();
            self.detener(ui.ctx(), proceso, true);
        }
    }

    fn detener(&mut self, ctx: &egui::Context, proceso: Medido, como_administrador: bool) {
        self.error = None;
        self.deteniendo = Some(Consulta::nueva(ctx, move || {
            let fallo = monitor::detener(&proceso, como_administrador).err()?;
            Some((proceso, fallo))
        }));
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
            .filter(|u| !self.solo_krust() || !dueno(u).is_empty())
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
        if !self.solo_krust() {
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

    /// Muestra los detalles de un proceso, o los quita si ya se veían.
    fn elegir(&mut self, ctx: &egui::Context, proceso: (u32, u64)) {
        self.error = None;
        let nuevo = self.elegido != Some(proceso);
        self.elegido = nuevo.then_some(proceso);
        self.orden =
            nuevo.then(|| Consulta::nueva(ctx, move || crate::pty::detalle_de_proceso(proceso.0)));
    }

    fn tabla(&mut self, ui: &mut egui::Ui, paleta: &Paleta, filas: &[Fila]) {
        let ancho = ui.available_width() - 12.0;
        // Bordes derechos de las columnas, desde el inicio de la fila.
        let con_terminal = !self.solo_krust() && ancho >= 560.0;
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
            let resp = ui.interact(rect, id, egui::Sense::click());
            tema::marcar_foco(ui, &resp);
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
            } else if self.solo_krust() {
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
                        let sangria = if self.solo_krust() { 24.0 } else { 8.0 };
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
                            self.elegir(ui.ctx(), clave(uso));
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
                        .size(12.0 * tema::escala(ui))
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
            self.detener(ctx, proceso, false);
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

/// Una medida de 0 a 100 con lo que la acompaña.
struct Medida<'a> {
    titulo: &'a str,
    valor: f32,
    /// Dónde empiezan «Alto» y «Saturado».
    limites: [f32; 2],
    detalle: &'a [String],
}

impl Medida<'_> {
    /// Zonas verde, ámbar y roja: desde, hasta y color.
    fn zonas(&self, paleta: &Paleta) -> [(f32, f32, egui::Color32); 3] {
        let [alto, saturado] = self.limites;
        [
            (0.0, alto, paleta.exito),
            (alto, saturado, paleta.advertencia),
            (saturado, 100.0, paleta.peligro),
        ]
    }

    /// Color y texto del estado: el color solo no basta.
    fn estado(&self, paleta: &Paleta) -> (egui::Color32, String) {
        use egui_phosphor::regular as iconos;
        if self.valor >= self.limites[1] {
            (paleta.peligro, format!("{} Saturado", iconos::WARNING))
        } else if self.valor >= self.limites[0] {
            (paleta.advertencia, format!("{} Alto", iconos::TREND_UP))
        } else {
            (paleta.exito, format!("{} Normal", iconos::CHECK_CIRCLE))
        }
    }
}

/// Lo que se ve de una zona sin encender.
const APAGADA: f32 = 0.28;

/// Tarjeta de una medida, con el diseño que se eligió en Ajustes.
fn indicador(ui: &mut egui::Ui, paleta: &Paleta, diseno: Indicadores, medida: &Medida) {
    let marco = egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, paleta.borde))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(12, 8));
    // Las dos tarjetas, del mismo alto aunque una tenga una línea más.
    let alto =
        4.0 * ui.text_style_height(&egui::TextStyle::Body) + 3.0 * ui.spacing().item_spacing.y;
    marco.show(ui, |ui| {
        ui.set_min_height(alto);
        ui.set_min_width(ui.available_width());
        match diseno {
            Indicadores::Tacometro => tacometro(ui, paleta, medida),
            Indicadores::Luces => luces(ui, paleta, medida),
            Indicadores::Numero => numero(ui, paleta, medida),
        }
    });
}

fn detalle(ui: &mut egui::Ui, medida: &Medida) {
    ui.spacing_mut().item_spacing.y = 1.0;
    for linea in medida.detalle {
        ui.add(egui::Label::new(egui::RichText::new(linea).weak()).truncate());
    }
}

/// Medio círculo con sus zonas y una aguja, como el de un auto.
fn tacometro(ui: &mut egui::Ui, paleta: &Paleta, medida: &Medida) {
    const RADIO: f32 = 46.0;
    const GRUESO: f32 = 10.0;
    let valor = medida.valor;
    ui.horizontal(|ui| {
        let tam = egui::vec2(2.0 * RADIO + GRUESO, RADIO + GRUESO + 20.0);
        let (zona, _) = ui.allocate_exact_size(tam, egui::Sense::hover());
        let centro = egui::pos2(zona.center().x, zona.min.y + GRUESO / 2.0 + RADIO);
        // De izquierda a derecha, por arriba.
        let en = |v: f32, radio: f32| {
            let angulo = std::f32::consts::PI * (1.0 + v / 100.0);
            centro + radio * egui::Vec2::angled(angulo)
        };
        let arco = |desde: f32, hasta: f32, color: egui::Color32| {
            let pasos = ((hasta - desde) / 2.5).ceil().max(1.0);
            let puntos = (0..=pasos as usize)
                .map(|n| en(desde + (hasta - desde) * n as f32 / pasos, RADIO))
                .collect();
            ui.painter().line(puntos, egui::Stroke::new(GRUESO, color));
        };
        for (desde, hasta, color) in medida.zonas(paleta) {
            // Una separación entre zonas, para distinguirlas sin el color.
            let hasta = if hasta < 100.0 { hasta - 1.5 } else { hasta };
            arco(desde, hasta, color.gamma_multiply(APAGADA));
            if valor > desde {
                arco(desde, hasta.min(valor), color);
            }
        }
        let aguja = egui::Stroke::new(2.5, paleta.texto);
        ui.painter()
            .line_segment([centro, en(valor, RADIO - GRUESO)], aguja);
        ui.painter().circle_filled(centro, 4.0, paleta.texto);
        ui.painter().text(
            egui::pos2(centro.x, zona.max.y),
            egui::Align2::CENTER_BOTTOM,
            format!("{valor:.0} %"),
            tema::letra(ui, 16.0),
            paleta.texto,
        );
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.label(medida.titulo);
            let (color, estado) = medida.estado(paleta);
            ui.colored_label(color, estado);
            detalle(ui, medida);
        });
    });
}

/// Fila de luces que se encienden de izquierda a derecha.
fn luces(ui: &mut egui::Ui, paleta: &Paleta, medida: &Medida) {
    const LUCES: usize = 20;
    const SEPARACION: f32 = 3.0;
    let (color, estado) = medida.estado(paleta);
    ui.horizontal(|ui| {
        ui.label(medida.titulo);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.colored_label(color, format!("{:.0} %  {estado}", medida.valor));
        });
    });
    let tam = egui::vec2(ui.available_width(), 18.0);
    let (zona, _) = ui.allocate_exact_size(tam, egui::Sense::hover());
    let paso = zona.width() / LUCES as f32;
    let zonas = medida.zonas(paleta);
    for n in 0..LUCES {
        let desde = n as f32 * 100.0 / LUCES as f32;
        let suya = zonas.iter().rev().find(|(inicio, ..)| desde >= *inicio);
        let color = suya.map_or(paleta.exito, |(.., color)| *color);
        let luz = egui::Rect::from_min_size(
            zona.min + egui::vec2(n as f32 * paso, 0.0),
            egui::vec2(paso - SEPARACION, zona.height()),
        );
        let encendida = medida.valor > desde;
        let color = color.gamma_multiply(if encendida { 1.0 } else { APAGADA });
        ui.painter().rect_filled(luz, 2.0, color);
    }
    let juntas = egui::RichText::new(medida.detalle.join(" · ")).weak();
    ui.add(egui::Label::new(juntas).truncate());
}

/// La cifra en grande y una franja, del color de su estado.
fn numero(ui: &mut egui::Ui, paleta: &Paleta, medida: &Medida) {
    let (color, estado) = medida.estado(paleta);
    let franja = ui.max_rect().with_max_x(ui.max_rect().min.x + 5.0);
    let alto = ui.min_size().y;
    ui.painter()
        .rect_filled(franja.with_max_y(franja.min.y + alto), 2.0, color);
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        let cifra = egui::RichText::new(format!("{:.0} %", medida.valor));
        ui.label(cifra.font(tema::letra(ui, 32.0)).color(color));
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.label(medida.titulo);
            ui.colored_label(color, estado);
            detalle(ui, medida);
        });
    });
}

fn dato(ui: &mut egui::Ui, paleta: &Paleta, nombre: &str, valor: &str) {
    ui.colored_label(paleta.texto_tenue, nombre);
    ui.label(valor);
    ui.add_space(12.0);
}

pub fn en_bytes(bytes: u64) -> String {
    let mb = bytes as f64 / f64::from(1 << 20);
    match mb.total_cmp(&1024.0) {
        Ordering::Less => format!("{mb:.1} MB"),
        _ => format!("{:.1} GB", mb / 1024.0),
    }
}
