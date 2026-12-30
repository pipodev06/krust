//! Árbol de archivos de la carpeta de la terminal con foco. Solo mira: no borra, mueve ni ejecuta.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;

use super::arbol_git::recortado;
use super::botones::{self, Boton};
use super::consulta::Consulta;
use super::discos::{self, Disco, Tipo};
use super::enlaces::{self, Destino};
use super::lateral::Salida;
use super::tema::{self, Paleta};

/// Cada cuánto se vuelve a leer lo que está a la vista.
const REFRESCO: Duration = Duration::from_secs(3);
/// Elementos de una carpeta que se listan.
const MAXIMO: usize = 2000;
/// Desde cuándo se dice que una carpeta tarda, como la de un disco desconectado.
const TARDA: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entrada {
    nombre: String,
    ruta: PathBuf,
    es_carpeta: bool,
}

/// Lo que se lista de una carpeta y cuántos elementos quedaron fuera. `None` si no se pudo leer.
type Contenido = Option<(Arc<[Entrada]>, usize)>;

pub struct Explorador {
    /// Si la terminal con foco puede cambiar de carpeta, o por qué no.
    pub terminal_libre: Result<(), &'static str>,
    /// Carpeta de la terminal.
    de_la_terminal: PathBuf,
    /// Carpeta que se muestra: la de la terminal, o una superior si se subió.
    raiz: PathBuf,
    abiertas: HashSet<PathBuf>,
    leidas: HashMap<PathBuf, Contenido>,
    consulta: Option<Consulta<HashMap<PathBuf, Contenido>>>,
    consultado: Option<Instant>,
    /// En vez de una carpeta, se muestran los discos.
    en_equipo: bool,
    discos: Option<Vec<Disco>>,
    consulta_de_discos: Option<Consulta<Vec<Disco>>>,
    /// Mostrar también lo que Windows marca como oculto y del sistema.
    con_sistema: bool,
}

impl Default for Explorador {
    fn default() -> Self {
        Self {
            terminal_libre: Err(""),
            de_la_terminal: PathBuf::new(),
            raiz: PathBuf::new(),
            abiertas: HashSet::new(),
            leidas: HashMap::new(),
            consulta: None,
            consultado: None,
            en_equipo: false,
            discos: None,
            consulta_de_discos: None,
            con_sistema: false,
        }
    }
}

impl Explorador {
    /// Pasa a la carpeta de la terminal si cambió. Vacía si no es de este equipo, como en SSH.
    pub fn seguir(&mut self, carpeta: &str) {
        let carpeta = Path::new(carpeta);
        if carpeta != self.de_la_terminal {
            self.de_la_terminal = carpeta.to_owned();
            self.ir_a(carpeta.to_owned());
        }
    }

    /// La terminal no está en una carpeta de este equipo.
    pub fn sin_carpeta(&self) -> bool {
        self.raiz.as_os_str().is_empty()
    }

    fn ir_a(&mut self, carpeta: PathBuf) {
        self.raiz = carpeta;
        self.en_equipo = false;
        self.consultado = None;
        // Si la anterior no responde, no hace falta esperarla.
        self.consulta = None;
    }

    fn leer(&mut self, ctx: &egui::Context) {
        if let Some(leidas) = self.consulta.as_mut().and_then(Consulta::tomar) {
            self.consulta = None;
            self.leidas = leidas.unwrap_or_default();
        }
        let toca = self.consultado.is_none_or(|c| c.elapsed() >= REFRESCO);
        if self.consulta.is_none() && toca {
            self.consultado = Some(Instant::now());
            let raiz = self.raiz.clone();
            let mut carpetas = vec![raiz.clone()];
            let abiertas = self.abiertas.iter();
            carpetas.extend(abiertas.filter(|a| self.a_la_vista(a)).cloned());
            let con_sistema = self.con_sistema;
            self.consulta = Some(Consulta::nueva(ctx, move || {
                let leer = |c: PathBuf| {
                    let contenido = contenido_de(&c, con_sistema);
                    (c, contenido)
                };
                Some(carpetas.into_iter().map(leer).collect())
            }));
        }
        ctx.request_repaint_after(REFRESCO);
    }

    /// Está bajo la raíz y no hay ninguna carpeta cerrada en medio.
    fn a_la_vista(&self, carpeta: &Path) -> bool {
        carpeta.starts_with(&self.raiz)
            && carpeta
                .ancestors()
                .take_while(|c| *c != self.raiz)
                .all(|c| self.abiertas.contains(c))
    }

    pub fn mostrar(&mut self, ui: &mut egui::Ui, paleta: &Paleta) -> Option<Salida> {
        if self.sin_carpeta() {
            tema::nota_centrada(ui, "Esta terminal no tiene una carpeta de este equipo.");
            return None;
        }
        if self.en_equipo {
            self.equipo(ui, paleta);
            return None;
        }
        self.leer(ui.ctx());
        let mut salida = self.cabecera(ui, paleta);
        ui.spacing_mut().item_spacing.y = 0.0;
        let raiz = self.raiz.clone();
        self.rama(ui, paleta, &raiz, 0, &mut salida);
        salida
    }

    /// Los discos, para entrar en uno.
    fn equipo(&mut self, ui: &mut egui::Ui, paleta: &Paleta) {
        if let Some(discos) = self.consulta_de_discos.as_mut().and_then(Consulta::tomar) {
            self.consulta_de_discos = None;
            self.discos = Some(discos.unwrap_or_default());
        }
        let titulo = format!("{}  Este equipo", egui_phosphor::regular::DESKTOP);
        ui.label(titulo);
        let mut destino = None;
        self.boton_de_volver(ui, &mut destino);
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        match &self.discos {
            None => tema::nota_centrada(ui, "Buscando discos…"),
            Some(discos) => {
                for disco in discos {
                    if fila_de_disco(ui, paleta, disco).clicked() {
                        destino = Some(disco.ruta.clone());
                    }
                }
            }
        }
        if let Some(destino) = destino {
            self.ir_a(destino);
        }
    }

    fn ver_equipo(&mut self, ctx: &egui::Context) {
        self.en_equipo = true;
        self.consulta_de_discos = Some(Consulta::nueva(ctx, || Some(discos::listar())));
    }

    /// Vuelve a la carpeta de la terminal, si se está mirando otra.
    fn boton_de_volver(&self, ui: &mut egui::Ui, destino: &mut Option<PathBuf>) {
        if self.raiz == self.de_la_terminal && !self.en_equipo {
            return;
        }
        let texto = format!(
            "{}  Volver a {}",
            egui_phosphor::regular::ARROW_U_UP_LEFT,
            nombre_de(&self.de_la_terminal)
        );
        let volver = ui.add(egui::Button::new(texto).truncate());
        if volver.on_hover_text("La carpeta de la terminal").clicked() {
            *destino = Some(self.de_la_terminal.clone());
        }
    }

    /// La ruta, con cada carpeta para subir hasta ella, y las opciones de la que se muestra.
    fn cabecera(&mut self, ui: &mut egui::Ui, paleta: &Paleta) -> Option<Salida> {
        let mut salida = None;
        let mut destino = None;
        let mut a_equipo = false;
        let sistema = self.con_sistema;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let superior = self.raiz.parent().map(Path::to_owned);
            let subir = Boton::nuevo(egui_phosphor::regular::ARROW_UP, "Carpeta superior")
                .angosto(true)
                .puede(superior.is_some() || discos::HAY_VARIOS);
            if subir.mostrar(ui).clicked() {
                a_equipo = superior.is_none();
                destino = superior;
            }
            let equipo = Boton::nuevo(egui_phosphor::regular::DESKTOP, "Este equipo")
                .ayuda("Cambiar de disco")
                .angosto(true);
            if discos::HAY_VARIOS && equipo.mostrar(ui).clicked() {
                a_equipo = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let raiz = self.raiz.clone();
                Boton::nuevo(egui_phosphor::regular::DOTS_THREE, "Opciones")
                    .ayuda("Lo que se puede hacer con esta carpeta")
                    .angosto(true)
                    .menu(ui, |ui| {
                        self.opciones(ui, &raiz, None, &mut salida);
                        if cfg!(windows) {
                            ui.separator();
                            ui.checkbox(&mut self.con_sistema, "Mostrar archivos del sistema");
                        }
                    });
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add_space(4.0);
                    let superiores: Vec<(String, String)> = self
                        .raiz
                        .ancestors()
                        .skip(1)
                        .map(|c| (nombre_de(c), c.to_string_lossy().into_owned()))
                        .collect();
                    let actual = nombre_de(&self.raiz);
                    let completa = self.raiz.to_string_lossy();
                    if let Some(lugar) = tramos(ui, paleta, &actual, &completa, &superiores) {
                        destino = self.raiz.ancestors().nth(lugar + 1).map(Path::to_owned);
                    }
                });
            });
        });
        self.boton_de_volver(ui, &mut destino);
        if let Some(destino) = destino {
            self.ir_a(destino);
        }
        if a_equipo {
            self.ver_equipo(ui.ctx());
        }
        if sistema != self.con_sistema {
            self.consulta = None;
            self.consultado = None;
        }
        ui.add_space(4.0);
        salida
    }

    /// Lo que se puede hacer con una carpeta o, si se da, con un `archivo` de ella. Devuelve si se
    /// pidió entrar en la carpeta.
    fn opciones(
        &self,
        ui: &mut egui::Ui,
        carpeta: &Path,
        archivo: Option<&Path>,
        salida: &mut Option<Salida>,
    ) -> bool {
        ui.set_min_width(200.0);
        let entrar = archivo.is_none()
            && carpeta != self.raiz
            && ui
                .button("Entrar aquí")
                .on_hover_text("También con doble clic")
                .clicked();
        let ir = ui.add_enabled(
            self.terminal_libre.is_ok(),
            egui::Button::new("Ir aquí en esta terminal"),
        );
        let ir = match self.terminal_libre {
            Err(motivo) => ir.on_disabled_hover_text(motivo),
            Ok(()) => ir,
        };
        if ir.clicked() {
            *salida = Some(Salida::IrACarpeta(carpeta.to_owned()));
        }
        if ui.button("Abrir una terminal aquí").clicked() {
            *salida = Some(Salida::TerminalEn(carpeta.to_owned()));
        }
        if ui.button("Copiar la ruta").clicked() {
            let ruta = archivo.unwrap_or(carpeta).to_string_lossy().into_owned();
            *salida = Some(Salida::Copiar(ruta));
        }
        entrar
    }

    fn rama(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        carpeta: &Path,
        nivel: usize,
        salida: &mut Option<Salida>,
    ) {
        let nota = |ui: &mut egui::Ui, texto: &str| {
            ui.horizontal(|ui| {
                ui.add_space(sangria(nivel) + 18.0);
                ui.weak(texto);
            });
        };
        let (entradas, fuera) = match self.leidas.get(carpeta) {
            None if self.consultado.is_some_and(|c| c.elapsed() > TARDA) => {
                return nota(ui, "Tarda en responder. ¿Está conectado?");
            }
            None => {
                ui.ctx().request_repaint_after(TARDA);
                return nota(ui, "Leyendo…");
            }
            Some(None) => return nota(ui, "No se pudo leer."),
            Some(Some((entradas, _))) if entradas.is_empty() => return nota(ui, "Vacía"),
            Some(Some((entradas, fuera))) => (Arc::clone(entradas), *fuera),
        };
        for entrada in entradas.iter() {
            let abierta = entrada.es_carpeta && self.abiertas.contains(&entrada.ruta);
            let resp = fila(
                ui,
                paleta,
                (&entrada.nombre, entrada.es_carpeta),
                &entrada.ruta,
                nivel,
                abierta,
            );
            if resp.double_clicked() && entrada.es_carpeta {
                self.ir_a(entrada.ruta.clone());
            } else if resp.clicked() {
                if !entrada.es_carpeta {
                    *salida = Some(Salida::Abrir(Destino::Archivo {
                        ruta: entrada.ruta.clone(),
                        linea: None,
                        columna: None,
                    }));
                } else if abierta {
                    self.abiertas.remove(&entrada.ruta);
                } else {
                    self.abiertas.insert(entrada.ruta.clone());
                    self.consultado = None;
                }
            }
            if abierta {
                self.rama(ui, paleta, &entrada.ruta, nivel + 1, salida);
            }
            if !ui.is_rect_visible(resp.rect) {
                continue;
            }
            let (de_quien, archivo) = if entrada.es_carpeta {
                (entrada.ruta.as_path(), None)
            } else {
                (carpeta, Some(entrada.ruta.as_path()))
            };
            let menu = botones::menu_de_fila(ui, &resp, sangria(nivel) + 34.0);
            let elegida = menu.show(|ui| self.opciones(ui, de_quien, archivo, salida));
            if elegida.is_some_and(|e| e.inner) {
                self.ir_a(entrada.ruta.clone());
            }
        }
        if fuera > 0 {
            nota(ui, &format!("y {fuera} más"));
        }
    }
}

/// Las últimas carpetas de la ruta que quepan; la que se muestra va siempre, cortada si hace falta.
/// `superiores` lleva el nombre y la ruta de cada una, de la más cercana a la raíz. Devuelve cuál se
/// pulsó.
pub(super) fn tramos(
    ui: &mut egui::Ui,
    paleta: &Paleta,
    actual: &str,
    completa: &str,
    superiores: &[(String, String)],
) -> Option<usize> {
    const SEPARACION: f32 = 16.0;
    let ancho = |texto: &str| {
        recortado(ui, texto, 13.0, paleta.texto, f32::INFINITY)
            .size()
            .x
    };
    let mut libre = ui.available_width() - ancho(actual);
    let caben = superiores
        .iter()
        .take_while(|(nombre, _)| {
            libre -= ancho(nombre) + SEPARACION;
            libre >= 0.0 && !nombre.is_empty()
        })
        .count();
    let mut elegida = None;
    for (lugar, (nombre, ruta)) in superiores[..caben].iter().enumerate().rev() {
        let texto = egui::RichText::new(nombre).font(tema::letra(ui, 13.0));
        let boton = egui::Button::new(texto.color(paleta.texto_tenue)).frame(false);
        if ui.add(boton).on_hover_text(ruta).clicked() {
            elegida = Some(lugar);
        }
        ui.label(
            egui::RichText::new(egui_phosphor::regular::CARET_RIGHT)
                .font(tema::letra(ui, 9.0))
                .color(paleta.texto_tenue),
        );
    }
    let actual = egui::RichText::new(actual).font(tema::letra(ui, 13.0));
    ui.add(
        egui::Label::new(actual.color(paleta.texto))
            .truncate()
            .selectable(false),
    )
    .on_hover_text(completa);
    elegida
}

pub(super) fn sangria(nivel: usize) -> f32 {
    4.0 + nivel as f32 * 14.0
}

/// Nombre de la carpeta, o la unidad si es la raíz del disco.
fn nombre_de(carpeta: &Path) -> String {
    match carpeta.file_name() {
        Some(nombre) => nombre.to_string_lossy().into_owned(),
        None => carpeta.to_string_lossy().into_owned(),
    }
}

/// Un archivo o, si se indica, una carpeta. `ruta` la distingue de las demás.
pub(super) fn fila(
    ui: &mut egui::Ui,
    paleta: &Paleta,
    (nombre, es_carpeta): (&str, bool),
    ruta: impl egui::AsIdSalt,
    nivel: usize,
    abierta: bool,
) -> egui::Response {
    let tam = egui::vec2(ui.available_width(), tema::alto_de_fila(ui));
    let (_, rect) = ui.allocate_space(tam);
    // Con la ruta y no con la posición: si aparece otro archivo, el menú abierto sigue en el suyo.
    let id = ui.scope_id().with(ruta);
    let resp = ui.interact(rect, id, egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    if resp.contains_pointer() || resp.context_menu_opened() {
        ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
    }
    tema::marcar_foco(ui, &resp);
    let x = rect.min.x + sangria(nivel);
    let icono = |x: f32, icono: &str, tam: f32, color| {
        let donde = egui::pos2(x, rect.center().y);
        let fuente = tema::letra(ui, tam);
        let centro = egui::Align2::CENTER_CENTER;
        ui.painter().text(donde, centro, icono, fuente, color);
    };
    if es_carpeta {
        let (flecha, carpeta) = if abierta {
            (
                egui_phosphor::regular::CARET_DOWN,
                egui_phosphor::regular::FOLDER_OPEN,
            )
        } else {
            (
                egui_phosphor::regular::CARET_RIGHT,
                egui_phosphor::regular::FOLDER,
            )
        };
        icono(x + 6.0, flecha, 10.0, paleta.texto_tenue);
        icono(x + 22.0, carpeta, 15.0, paleta.primario);
    } else {
        icono(
            x + 22.0,
            egui_phosphor::regular::FILE,
            15.0,
            paleta.texto_tenue,
        );
    }
    // Lo que empieza con punto suele ser configuración: se ve, pero más apagado.
    let color = if nombre.starts_with('.') {
        paleta.texto_tenue
    } else {
        paleta.texto
    };
    let inicio = x + 34.0;
    let dibujado = recortado(ui, nombre, 13.0, color, rect.max.x - 6.0 - inicio);
    let donde = egui::pos2(inicio, rect.center().y - dibujado.size().y / 2.0);
    let cortado = dibujado.elided;
    ui.painter().galley(donde, dibujado, color);
    if cortado {
        resp.on_hover_text(nombre)
    } else {
        resp
    }
}

fn fila_de_disco(ui: &mut egui::Ui, paleta: &Paleta, disco: &Disco) -> egui::Response {
    use egui_phosphor::regular as iconos;
    let tam = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    let (rect, resp) = ui.allocate_exact_size(tam, egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
    }
    tema::marcar_foco(ui, &resp);
    let (icono, tipo) = match disco.tipo {
        Tipo::Fijo => (iconos::HARD_DRIVE, String::new()),
        Tipo::Extraible => (iconos::USB, "Extraíble".to_owned()),
        Tipo::Red => (iconos::NETWORK, "De red".to_owned()),
        Tipo::Optico => (iconos::DISC, "CD o DVD".to_owned()),
    };
    let detalle = disco
        .libre
        .map_or(tipo, |l| format!("{} libres", super::monitor::en_bytes(l)));
    let y = rect.center().y;
    ui.painter().text(
        egui::pos2(rect.min.x + 14.0, y),
        egui::Align2::CENTER_CENTER,
        icono,
        tema::letra(ui, 16.0),
        paleta.primario,
    );
    let detalle = ui.painter().text(
        egui::pos2(rect.max.x - 6.0, y),
        egui::Align2::RIGHT_CENTER,
        detalle,
        tema::letra(ui, 11.0),
        paleta.texto_tenue,
    );
    let x = rect.min.x + 30.0;
    let titulo = recortado(
        ui,
        &disco.titulo(),
        13.0,
        paleta.texto,
        detalle.min.x - 8.0 - x,
    );
    let donde = egui::pos2(x, y - titulo.size().y / 2.0);
    ui.painter().galley(donde, titulo, paleta.texto);
    resp.on_hover_text(disco.titulo())
}

/// Primero las carpetas, y cada grupo por nombre sin distinguir mayúsculas.
///
/// Windows envía las credenciales del usuario con solo consultar una ruta de otro equipo, así que un
/// enlace que lleve a la red se lista como un archivo, sin tocar su destino.
fn contenido_de(carpeta: &Path, con_sistema: bool) -> Contenido {
    if enlaces::es_de_red(carpeta) {
        return None;
    }
    let mut entradas: Vec<Entrada> = std::fs::read_dir(carpeta)
        .ok()?
        .flatten()
        .filter(|e| con_sistema || !discos::es_del_sistema(e))
        .map(|e| {
            let ruta = e.path();
            Entrada {
                nombre: e.file_name().to_string_lossy().into_owned(),
                es_carpeta: match e.file_type() {
                    // De un enlace importa a dónde lleva.
                    Ok(tipo) if !tipo.is_symlink() => tipo.is_dir(),
                    _ => !enlaces::es_de_red(&ruta) && ruta.is_dir(),
                },
                ruta,
            }
        })
        .collect();
    entradas.sort_by_cached_key(|e| (!e.es_carpeta, e.nombre.to_lowercase()));
    let fuera = entradas.len().saturating_sub(MAXIMO);
    entradas.truncate(MAXIMO);
    Some((entradas.into(), fuera))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Un cuadro con esos eventos; devuelve el cursor y lo que se pidió.
    fn cuadro(
        ctx: &egui::Context,
        explorador: &mut Explorador,
        tiempo: f64,
        eventos: Vec<egui::Event>,
    ) -> (egui::CursorIcon, Option<Salida>) {
        let entrada = egui::RawInput {
            time: Some(tiempo),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(300.0, 400.0),
            )),
            events: eventos,
            ..Default::default()
        };
        let mut salida = None;
        let paleta = super::super::tema::paleta_actual(ctx);
        let mut fin = ctx.run_ui(entrada, |ui| {
            // Sin tocar el disco: el contenido ya está leído.
            explorador.consultado = Some(Instant::now());
            salida = explorador.mostrar(ui, paleta);
        });
        fin.textures_delta.clear();
        (fin.platform_output.cursor_icon, salida)
    }

    #[test]
    fn doble_clic_entra_en_la_carpeta_y_lo_pulsable_muestra_la_manito() {
        let ctx = egui::Context::default();
        super::super::tema::mostrar_lo_pulsable(&ctx);
        let (raiz, dentro) = (PathBuf::from("base"), PathBuf::from("base").join("dentro"));
        let entrada = Entrada {
            nombre: "dentro".to_owned(),
            ruta: dentro.clone(),
            es_carpeta: true,
        };
        let mut explorador = Explorador::default();
        explorador.seguir("base");
        explorador
            .leidas
            .insert(raiz.clone(), Some((Arc::from([entrada]), 0)));
        cuadro(&ctx, &mut explorador, 0.0, Vec::new());
        // La fila, debajo de la cabecera.
        let fila = (20..100)
            .step_by(4)
            .map(|y| egui::pos2(60.0, y as f32))
            .enumerate()
            .find(|(i, p)| {
                let mover = vec![egui::Event::PointerMoved(*p)];
                cuadro(&ctx, &mut explorador, 1.0 + *i as f64 / 10.0, mover);
                let icono = cuadro(&ctx, &mut explorador, 1.05 + *i as f64 / 10.0, vec![]).0;
                icono == egui::CursorIcon::PointingHand
            })
            .map(|(_, p)| p)
            .expect("la fila muestra la manito");
        let boton = |pressed| egui::Event::PointerButton {
            pos: fila,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for (i, pulsado) in [true, false, true, false].into_iter().enumerate() {
            let tiempo = 5.0 + i as f64 * 0.05;
            cuadro(&ctx, &mut explorador, tiempo, vec![boton(pulsado)]);
        }
        assert_eq!(explorador.raiz, dentro);
        // Más abajo no hay nada que pulsar.
        let vacio = vec![egui::Event::PointerMoved(egui::pos2(60.0, 390.0))];
        cuadro(&ctx, &mut explorador, 6.0, vacio);
        let icono = cuadro(&ctx, &mut explorador, 6.1, Vec::new()).0;
        assert_eq!(icono, egui::CursorIcon::Default);
    }
}
