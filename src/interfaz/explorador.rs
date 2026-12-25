//! Árbol de archivos de la carpeta de la terminal con foco. Solo mira: no borra, mueve ni ejecuta.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;

use super::arbol_git::recortado;
use super::consulta::Consulta;
use super::enlaces::Destino;
use super::lateral::Salida;
use super::tema::Paleta;

/// Cada cuánto se vuelve a leer lo que está a la vista.
const REFRESCO: Duration = Duration::from_secs(3);
/// Elementos de una carpeta que se listan.
const MAXIMO: usize = 2000;
const ALTO_FILA: f32 = 24.0;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entrada {
    nombre: String,
    ruta: PathBuf,
    es_carpeta: bool,
}

/// `None` si no se pudo leer.
type Contenido = Option<Vec<Entrada>>;

#[derive(Default)]
pub struct Explorador {
    /// Carpeta de la terminal.
    de_la_terminal: PathBuf,
    /// Carpeta que se muestra: la de la terminal, o una superior si se subió.
    raiz: PathBuf,
    abiertas: HashSet<PathBuf>,
    leidas: HashMap<PathBuf, Contenido>,
    consulta: Option<Consulta<HashMap<PathBuf, Contenido>>>,
    consultado: Option<Instant>,
}

impl Explorador {
    /// Pasa a la carpeta de la terminal si cambió.
    pub fn seguir(&mut self, carpeta: &str) {
        let carpeta = Path::new(carpeta);
        if !carpeta.as_os_str().is_empty() && carpeta != self.de_la_terminal {
            self.de_la_terminal = carpeta.to_owned();
            self.ir_a(carpeta.to_owned());
        }
    }

    fn ir_a(&mut self, carpeta: PathBuf) {
        self.raiz = carpeta;
        self.consultado = None;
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
            carpetas.extend(abiertas.filter(|a| a.starts_with(&raiz)).cloned());
            self.consulta = Some(Consulta::nueva(ctx, move || {
                let leer = |c: PathBuf| {
                    let contenido = contenido_de(&c);
                    (c, contenido)
                };
                Some(carpetas.into_iter().map(leer).collect())
            }));
        }
        ctx.request_repaint_after(REFRESCO);
    }

    pub fn mostrar(&mut self, ui: &mut egui::Ui, paleta: &Paleta) -> Option<Salida> {
        if self.raiz.as_os_str().is_empty() {
            ui.weak("Esta terminal no tiene una carpeta de este equipo.");
            return None;
        }
        self.leer(ui.ctx());
        self.cabecera(ui, paleta);
        ui.spacing_mut().item_spacing.y = 0.0;
        let raiz = self.raiz.clone();
        let mut salida = None;
        self.rama(ui, paleta, &raiz, 0, &mut salida);
        salida
    }

    fn cabecera(&mut self, ui: &mut egui::Ui, paleta: &Paleta) {
        ui.horizontal(|ui| {
            let superior = self.raiz.parent().map(Path::to_owned);
            let subir = egui::Button::new(egui_phosphor::regular::ARROW_UP).frame(false);
            let subir = ui.add_enabled(superior.is_some(), subir);
            if subir.on_hover_text("Carpeta superior").clicked()
                && let Some(superior) = superior
            {
                self.ir_a(superior);
            }
            if self.raiz != self.de_la_terminal {
                let volver =
                    egui::Button::new(egui_phosphor::regular::TERMINAL_WINDOW).frame(false);
                let volver = ui.add(volver);
                if volver
                    .on_hover_text("Volver a la carpeta de la terminal")
                    .clicked()
                {
                    self.ir_a(self.de_la_terminal.clone());
                }
            }
            let completa = self.raiz.to_string_lossy();
            let nombre = self.raiz.file_name().map(|n| n.to_string_lossy());
            let nombre = nombre.unwrap_or_else(|| completa.clone());
            let texto = egui::RichText::new(nombre).color(paleta.texto);
            ui.add(egui::Label::new(texto).truncate().selectable(false))
                .on_hover_text(completa);
        });
        ui.add_space(4.0);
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
        let entradas = match self.leidas.get(carpeta) {
            None => return nota(ui, "Leyendo…"),
            Some(None) => return nota(ui, "No se pudo leer."),
            Some(Some(entradas)) if entradas.is_empty() => return nota(ui, "Vacía"),
            Some(Some(entradas)) => entradas.clone(),
        };
        for entrada in entradas.iter().take(MAXIMO) {
            let abierta = entrada.es_carpeta && self.abiertas.contains(&entrada.ruta);
            let resp = fila(ui, paleta, entrada, nivel, abierta);
            if resp.clicked() {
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
            // Bajo la fila y no en el puntero, como el de las pestañas.
            let donde = resp.rect.left_bottom() + egui::vec2(sangria(nivel) + 34.0, 0.0);
            let menu = egui::Popup::context_menu(&resp).at_position(donde);
            menu.show(|ui| {
                ui.set_min_width(180.0);
                if ui.button("Abrir una terminal aquí").clicked() {
                    let aqui = if entrada.es_carpeta {
                        &entrada.ruta
                    } else {
                        carpeta
                    };
                    *salida = Some(Salida::TerminalEn(aqui.to_owned()));
                    ui.close();
                }
                if ui.button("Copiar la ruta").clicked() {
                    let ruta = entrada.ruta.to_string_lossy().into_owned();
                    *salida = Some(Salida::Copiar(ruta));
                    ui.close();
                }
            });
            if abierta {
                self.rama(ui, paleta, &entrada.ruta, nivel + 1, salida);
            }
        }
        if entradas.len() > MAXIMO {
            nota(ui, &format!("y {} más", entradas.len() - MAXIMO));
        }
    }
}

fn sangria(nivel: usize) -> f32 {
    4.0 + nivel as f32 * 14.0
}

fn fila(
    ui: &mut egui::Ui,
    paleta: &Paleta,
    entrada: &Entrada,
    nivel: usize,
    abierta: bool,
) -> egui::Response {
    let tam = egui::vec2(ui.available_width(), ALTO_FILA);
    let (rect, resp) = ui.allocate_exact_size(tam, egui::Sense::CLICK);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    if resp.hovered() || resp.context_menu_opened() {
        ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
    }
    let x = rect.min.x + sangria(nivel);
    let icono = |x: f32, icono: &str, tam: f32, color| {
        let donde = egui::pos2(x, rect.center().y);
        let fuente = egui::FontId::proportional(tam);
        let centro = egui::Align2::CENTER_CENTER;
        ui.painter().text(donde, centro, icono, fuente, color);
    };
    if entrada.es_carpeta {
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
    let color = if entrada.nombre.starts_with('.') {
        paleta.texto_tenue
    } else {
        paleta.texto
    };
    let inicio = x + 34.0;
    let nombre = recortado(ui, &entrada.nombre, 13.0, color, rect.max.x - 6.0 - inicio);
    let donde = egui::pos2(inicio, rect.center().y - nombre.size().y / 2.0);
    ui.painter().galley(donde, nombre, color);
    resp
}

/// Primero las carpetas, y cada grupo por nombre sin distinguir mayúsculas.
fn contenido_de(carpeta: &Path) -> Contenido {
    let mut entradas: Vec<Entrada> = std::fs::read_dir(carpeta)
        .ok()?
        .flatten()
        .map(|e| {
            let ruta = e.path();
            Entrada {
                nombre: e.file_name().to_string_lossy().into_owned(),
                es_carpeta: match e.file_type() {
                    // De un enlace importa a dónde lleva.
                    Ok(tipo) if !tipo.is_symlink() => tipo.is_dir(),
                    _ => ruta.is_dir(),
                },
                ruta,
            }
        })
        .collect();
    entradas.sort_by_cached_key(|e| (!e.es_carpeta, e.nombre.to_lowercase()));
    Some(entradas)
}
