//! Panel lateral: lista de sesiones (con el estado de los agentes que corren en ellas) y las
//! rutas de archivo que han aparecido en la salida del panel con foco.

use std::collections::{HashMap, HashSet};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

use super::agentes::{Agente, Cuenta};
use super::arbol_git::{self, recortado};
use super::avisos;
use super::consulta::Consulta;
use super::enlaces::{self, Destino, Objetivo};
use super::git;
use super::tema::Paleta;
use crate::configuracion::{Configuracion, Perfil, ssh};
use crate::terminal::grilla::Grilla;

/// Cuántas líneas hacia atrás se examinan en busca de rutas.
const LINEAS_EXAMINADAS: usize = 1500;
/// Máximo de archivos que se listan.
const MAX_ARCHIVOS: usize = 40;
/// Cada cuánto se vuelve a examinar la salida.
const REFRESCO: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Vista {
    Sesiones,
    Agentes,
    Archivos,
    Git,
    Perfiles,
    Avisos,
}

/// Si un servidor SSH responde.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Alcance {
    Probando,
    Responde,
    NoResponde,
}

/// Cada cuánto se vuelve a probar si los servidores responden.
const REPRUEBA: Duration = Duration::from_secs(30);
const ESPERA_CONEXION: Duration = Duration::from_secs(2);

/// Qué está pasando en una sesión, resumido para la lista.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Estado {
    Quieta,
    Escribiendo,
    /// Terminó de escribir mientras no se miraba.
    Lista,
    /// Mandó una campana.
    Campana,
    /// Un agente espera que apruebes algo.
    PidePermiso,
}

/// Una fila de la lista de sesiones.
#[derive(Clone)]
pub struct FilaSesion {
    pub pestana: usize,
    pub panel: usize,
    pub titulo: String,
    pub icono: &'static str,
    /// Nombre del agente de IA que corre en ella.
    pub agente: Option<&'static str>,
    pub estado: Estado,
    pub activa: bool,
    /// Rama de git; si no hay, la carpeta o el servidor.
    pub lugar: String,
    pub en_rama: bool,
    /// Tiempo sin escribir nada.
    pub inactiva: Duration,
}

impl FilaSesion {
    /// Un agente que terminó sin que lo vieras o que pide permiso.
    pub fn te_espera(&self) -> bool {
        self.agente.is_some()
            && matches!(
                self.estado,
                Estado::PidePermiso | Estado::Campana | Estado::Lista
            )
    }

    /// Primero lo que más urge.
    pub fn urgencia(&self) -> u8 {
        match self.estado {
            Estado::PidePermiso => 0,
            Estado::Campana => 1,
            Estado::Lista => 2,
            Estado::Escribiendo => 3,
            Estado::Quieta => 4,
        }
    }
}

/// Lo que cambió en el repositorio desde que empezó un agente.
struct Revision {
    panel: usize,
    /// Cuándo se pidió la última vez y la consulta en marcha.
    pedida: Option<Instant>,
    consulta: Option<Consulta<Vec<git::Cambio>>>,
    cambios: Option<Vec<git::Cambio>>,
}

/// Diferencias de un archivo, abiertas sobre la terminal.
struct Diferencia {
    titulo: String,
    lineas: Consulta<Vec<String>>,
}

fn nombre_de_grupo(perfil: &Perfil) -> &'static str {
    match perfil.es_remoto() {
        false => "Terminales",
        true if perfil.es_ssh() => "Servidores SSH",
        true => "Telnet y serie",
    }
}

/// Lo que el usuario pidió en el panel lateral.
pub enum Salida {
    /// Ir a un panel, que puede estar en otra ventana.
    Ir(usize),
    /// Contar los cambios del agente de ese panel desde ahora.
    MarcarRevisado(usize),
    Abrir(Destino),
    NuevaPestana(Perfil),
    /// Texto para el portapapeles (el hash de un commit).
    Copiar(String),
    /// Aprobar que se consulte git en ese repositorio.
    Confiar(PathBuf),
}

/// Un archivo mencionado en la salida.
struct Archivo {
    ruta: PathBuf,
    linea: Option<u32>,
    columna: Option<u32>,
    nombre: String,
    carpeta: String,
}

pub struct Lateral {
    pub visible: bool,
    vista: Vista,
    archivos: Vec<Archivo>,
    calculado: Option<(usize, Instant)>,
    /// Resultado de resolver cada texto de ruta, para no consultar el disco una y otra vez.
    cache: HashMap<String, Option<Destino>>,
    alcance: Arc<Mutex<HashMap<String, Alcance>>>,
    sondeado: HashMap<String, Instant>,
    /// Último estado de git consultado en segundo plano.
    git: Arc<Mutex<Option<git::Resultado>>>,
    git_ocupado: Arc<AtomicBool>,
    git_consultado: Option<(String, Instant)>,
    /// Repositorios que el usuario aprobó consultar (`git::clave_de`).
    aprobados: HashSet<String>,
    /// Commit desplegado en el árbol.
    detalle: Option<(String, Consulta<git::DetalleCommit>)>,
    diferencia: Option<Diferencia>,
    revision: Option<Revision>,
    /// Rama de cada carpeta y cuándo se leyó.
    ramas: HashMap<String, (Instant, Option<String>)>,
}

/// Archivo con los repositorios aprobados, uno por línea, junto a `config.toml`.
fn ruta_de_aprobados() -> Option<PathBuf> {
    Some(
        Configuracion::ruta()?
            .parent()?
            .join("repositorios-de-confianza.txt"),
    )
}

fn leer_aprobados() -> HashSet<String> {
    ruta_de_aprobados()
        .and_then(|ruta| std::fs::read_to_string(ruta).ok())
        .map(|texto| texto.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn guardar_aprobados(aprobados: &HashSet<String>) -> Result<(), String> {
    let ruta = ruta_de_aprobados().ok_or("No se encontró la carpeta de configuración.")?;
    let mut lineas: Vec<&str> = aprobados.iter().map(String::as_str).collect();
    lineas.sort_unstable();
    std::fs::write(ruta, lineas.join("\n"))
        .map_err(|e| format!("No se pudo recordar el repositorio aprobado: {e}"))
}

impl Lateral {
    pub fn nuevo(visible: bool) -> Self {
        Self {
            visible,
            vista: Vista::Sesiones,
            archivos: Vec::new(),
            calculado: None,
            cache: HashMap::new(),
            alcance: Arc::new(Mutex::new(HashMap::new())),
            sondeado: HashMap::new(),
            git: Arc::new(Mutex::new(None)),
            git_ocupado: Arc::new(AtomicBool::new(false)),
            git_consultado: None,
            aprobados: leer_aprobados(),
            detalle: None,
            diferencia: None,
            revision: None,
            ramas: HashMap::new(),
        }
    }

    /// Vuelve a buscar rutas en la salida del panel `id` si pasó el tiempo o cambió el panel.
    /// `inicial` es la carpeta en la que se abrió: vale mientras el shell no anuncie otra.
    pub fn refrescar(&mut self, ctx: &egui::Context, id: usize, grilla: &Grilla, inicial: &str) {
        if self.vista == Vista::Git {
            let anunciada = grilla.directorio.as_str();
            let carpeta = if anunciada.is_empty() {
                inicial
            } else {
                anunciada
            };
            self.consultar_git(ctx, carpeta);
        }
        if self.vista != Vista::Archivos {
            return;
        }
        if let Some((anterior, cuando)) = self.calculado
            && anterior == id
            && cuando.elapsed() < REFRESCO
        {
            return;
        }
        self.calculado = Some((id, Instant::now()));
        if self.cache.len() > 2000 {
            self.cache.clear();
        }
        let directorio = grilla.directorio.clone();
        let mut encontrados: Vec<Archivo> = Vec::new();
        let total = grilla.total_lineas();
        // Las filas partidas por el ancho se juntan en una sola línea lógica.
        let desde = total.saturating_sub(LINEAS_EXAMINADAS);
        let mut logicas: Vec<Vec<char>> = Vec::new();
        let mut continua = false;
        for absoluta in desde..total {
            let Some(fila) = grilla.linea_en_caracteres(absoluta) else {
                continue;
            };
            match logicas.last_mut() {
                Some(anterior) if continua => anterior.extend(fila),
                _ => logicas.push(fila),
            }
            continua = grilla.fila_envuelta(absoluta);
        }
        'filas: for celdas in logicas.into_iter().rev() {
            let mut c = 0;
            while c < celdas.len() {
                if enlaces::es_borde(celdas[c]) {
                    c += 1;
                    continue;
                }
                match enlaces::buscar(&celdas, c) {
                    Some(enlace) => {
                        c = enlace.fin.max(c + 1);
                        let Objetivo::Ruta { texto, .. } = &enlace.objetivo else {
                            continue;
                        };
                        let clave = format!("{texto}|{directorio}");
                        let destino = self
                            .cache
                            .entry(clave)
                            .or_insert_with(|| enlaces::resolver(&enlace.objetivo, &directorio))
                            .clone();
                        if let Some(Destino::Archivo {
                            ruta,
                            linea,
                            columna,
                        }) = destino
                            && ruta.is_file()
                            && !encontrados.iter().any(|a| a.ruta == ruta)
                        {
                            let nombre = ruta
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            let carpeta = ruta
                                .parent()
                                .map(|p| p.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            encontrados.push(Archivo {
                                ruta,
                                linea,
                                columna,
                                nombre,
                                carpeta,
                            });
                            if encontrados.len() >= MAX_ARCHIVOS {
                                break 'filas;
                            }
                        }
                    }
                    None => {
                        while c < celdas.len() && !enlaces::es_borde(celdas[c]) {
                            c += 1;
                        }
                    }
                }
            }
        }
        self.archivos = encontrados;
    }

    /// Dibuja el contenido del panel; devuelve lo que el usuario eligió.
    pub fn mostrar(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        filas: &[FilaSesion],
        otras: &[FilaSesion],
        enfocado: Option<(&mut Agente, String)>,
        perfiles: &[Perfil],
    ) -> Option<Salida> {
        let mut salida = None;
        ui.add_space(6.0);
        let esperan = filas.iter().chain(otras).any(FilaSesion::te_espera);
        self.elegir_vista(ui, paleta, esperan);
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt(self.vista as u8)
            .auto_shrink([false, false])
            .show(ui, |ui| match self.vista {
                Vista::Sesiones => {
                    if let Some(s) = sesiones(ui, paleta, filas) {
                        salida = Some(s);
                    }
                }
                Vista::Agentes => {
                    if let Some(s) = self.agentes(ui, paleta, filas, otras, enfocado) {
                        salida = Some(s);
                    }
                }
                Vista::Archivos => {
                    if let Some(s) = self.archivos(ui, paleta) {
                        salida = Some(s);
                    }
                }
                Vista::Git => {
                    if let Some(s) = self.vista_git(ui, paleta) {
                        salida = Some(s);
                    }
                }
                Vista::Perfiles => {
                    if let Some(s) = self.perfiles(ui, paleta, perfiles) {
                        salida = Some(s);
                    }
                }
                Vista::Avisos => {
                    if let Some(s) = lista_de_avisos(ui, paleta) {
                        salida = Some(s);
                    }
                }
            });
        salida
    }

    /// Botones de las vistas, siempre en una fila: si no caben, solo la activa lleva texto.
    /// `esperan`: algún agente te espera.
    fn elegir_vista(&mut self, ui: &mut egui::Ui, paleta: &Paleta, esperan: bool) {
        const ALTO: f32 = 28.0;
        /// Las cinco que hay entre los seis botones.
        const SEPARACIONES: f32 = 20.0;
        let vistas = [
            (
                Vista::Sesiones,
                egui_phosphor::regular::TREE_STRUCTURE,
                "Sesiones",
            ),
            (Vista::Agentes, egui_phosphor::regular::SPARKLE, "Agentes"),
            (
                Vista::Archivos,
                egui_phosphor::regular::FILE_CODE,
                "Archivos",
            ),
            (Vista::Git, egui_phosphor::regular::GIT_BRANCH, "Git"),
            (Vista::Perfiles, egui_phosphor::regular::GLOBE, "Perfiles"),
            (Vista::Avisos, egui_phosphor::regular::BELL, "Avisos"),
        ];
        let anchos: Vec<f32> = vistas
            .iter()
            .map(|(_, _, nombre)| {
                recortado(ui, nombre, 13.0, paleta.texto, f32::INFINITY)
                    .size()
                    .x
                    + 42.0
            })
            .collect();
        let ancho_total = ui.available_width();
        let todas = anchos.iter().sum::<f32>() + SEPARACIONES <= ancho_total;
        // En un panel angosto los demás botones se estrechan, y si aun así no caben, ninguno lleva
        // texto: si la fila midiera más que el panel, quedaría un hueco junto a la terminal.
        let de_la_activa = vistas
            .iter()
            .zip(&anchos)
            .find(|((vista, ..), _)| *vista == self.vista)
            .map_or(0.0, |(_, ancho)| *ancho);
        let resto = (ancho_total - de_la_activa - SEPARACIONES) / 5.0;
        let texto_en_activa = resto >= 26.0;
        let de_icono = if texto_en_activa {
            resto.min(34.0)
        } else {
            ((ancho_total - SEPARACIONES) / 6.0).clamp(20.0, 34.0)
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for ((vista, icono, nombre), ancho) in vistas.into_iter().zip(anchos) {
                let activa = self.vista == vista;
                let con_texto = todas || (activa && texto_en_activa);
                let tam = egui::vec2(if con_texto { ancho } else { de_icono }, ALTO);
                let (rect, resp) = ui.allocate_exact_size(tam, egui::Sense::CLICK);
                let color = if activa {
                    paleta.primario
                } else if resp.hovered() {
                    paleta.texto
                } else {
                    paleta.texto_tenue
                };
                if activa || resp.hovered() {
                    let fondo = if activa {
                        paleta.primario_suave
                    } else {
                        paleta.superficie_2
                    };
                    ui.painter().rect_filled(rect, 6.0, fondo);
                }
                let x_icono = if con_texto {
                    rect.min.x + 17.0
                } else {
                    rect.center().x
                };
                ui.painter().text(
                    egui::pos2(x_icono, rect.center().y),
                    egui::Align2::CENTER_CENTER,
                    icono,
                    egui::FontId::proportional(16.0),
                    color,
                );
                let nuevos = vista == Vista::Avisos && !activa && avisos::hay_sin_ver();
                if nuevos || (vista == Vista::Agentes && esperan) {
                    ui.painter().circle_filled(
                        egui::pos2(x_icono + 9.0, rect.min.y + 7.0),
                        3.5,
                        paleta.advertencia,
                    );
                }
                if con_texto {
                    ui.painter().text(
                        egui::pos2(rect.min.x + 30.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        nombre,
                        egui::FontId::proportional(13.0),
                        color,
                    );
                }
                let resp = if con_texto {
                    resp
                } else {
                    resp.on_hover_text(nombre)
                };
                if resp.clicked() {
                    self.vista = vista;
                    self.calculado = None;
                }
            }
        });
    }

    /// Rama de git de una carpeta, releída cada pocos segundos.
    pub fn rama_de(&mut self, carpeta: &str) -> Option<String> {
        const VIGENCIA: Duration = Duration::from_secs(3);
        if let Some((cuando, rama)) = self.ramas.get(carpeta)
            && cuando.elapsed() < VIGENCIA
        {
            return rama.clone();
        }
        if self.ramas.len() > 100 {
            self.ramas.clear();
        }
        let rama = git::rama_de(Path::new(carpeta));
        self.ramas
            .insert(carpeta.to_owned(), (Instant::now(), rama.clone()));
        rama
    }

    /// Hay una diferencia abierta: el teclado es para ella.
    pub fn hay_diferencia(&self) -> bool {
        self.diferencia.is_some()
    }

    /// Ventana con las diferencias del archivo elegido. Escape la cierra.
    pub fn mostrar_diferencia(&mut self, ctx: &egui::Context, paleta: &Paleta) {
        let Some(diferencia) = &mut self.diferencia else {
            return;
        };
        let mut abierta = true;
        let area = ctx.content_rect().size();
        let tamano = egui::vec2((area.x * 0.7).max(400.0), (area.y * 0.7).max(180.0));
        super::tema::ventana(ctx, &diferencia.titulo)
            .id(egui::Id::unique("diferencia_de_git"))
            .open(&mut abierta)
            .default_size(tamano)
            .max_size(area - egui::vec2(40.0, 80.0))
            // Centrada con su esquina: con `pivot` en el centro, al cambiar de tamaño egui la mueve
            // según el del cuadro anterior y tiembla.
            .default_pos(ctx.content_rect().center() - tamano / 2.0)
            .show(ctx, |ui| {
                let lineas = match diferencia.lineas.revisar() {
                    None => {
                        ui.weak("Consultando git…");
                        return;
                    }
                    Some(None) => {
                        ui.weak("No se pudieron leer las diferencias.");
                        return;
                    }
                    Some(Some(lineas)) if lineas.is_empty() => {
                        ui.weak("Sin diferencias de contenido.");
                        return;
                    }
                    Some(Some(lineas)) => lineas,
                };
                ui.spacing_mut().item_spacing.y = 1.0;
                let alto = ui.text_style_height(&egui::TextStyle::Monospace);
                egui::ScrollArea::both()
                    .auto_shrink([false, false])
                    .show_rows(ui, alto, lineas.len(), |ui, rango| {
                        for linea in &lineas[rango] {
                            let color = match linea.as_bytes().first() {
                                Some(b'+') => paleta.exito,
                                Some(b'-') => paleta.peligro,
                                Some(b'@') => paleta.info,
                                _ => paleta.texto_tenue,
                            };
                            let texto = egui::RichText::new(linea).monospace().color(color);
                            ui.add(egui::Label::new(texto).extend());
                        }
                    });
            });
        if !abierta || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.diferencia = None;
        }
    }

    /// Consulta git en segundo plano cuando cambia la carpeta o pasan unos segundos.
    fn consultar_git(&mut self, ctx: &egui::Context, directorio: &str) {
        const CADA: Duration = Duration::from_secs(3);
        if let Some((anterior, cuando)) = &self.git_consultado
            && anterior == directorio
            && cuando.elapsed() < CADA
        {
            return;
        }
        if self.git_ocupado.swap(true, Ordering::SeqCst) {
            return;
        }
        let cambio_de_carpeta = self
            .git_consultado
            .as_ref()
            .is_none_or(|(anterior, _)| anterior != directorio);
        self.git_consultado = Some((directorio.to_owned(), Instant::now()));
        if cambio_de_carpeta && let Ok(mut actual) = self.git.lock() {
            *actual = None;
        }
        let directorio = directorio.to_owned();
        let aprobados = self.aprobados.clone();
        let destino = Arc::clone(&self.git);
        let ocupado = Arc::clone(&self.git_ocupado);
        let (ctx, ventana) = (ctx.clone(), ctx.viewport_id());
        std::thread::spawn(move || {
            let resultado = git::consultar(&directorio, &aprobados);
            if let Ok(mut actual) = destino.lock() {
                *actual = Some(resultado);
            }
            ocupado.store(false, Ordering::SeqCst);
            ctx.request_repaint_of(ventana);
        });
    }

    /// Anota que el usuario aprobó el repositorio y lo consulta enseguida.
    pub fn confiar(&mut self, raiz: &Path) -> Result<(), String> {
        self.aprobados.insert(git::clave_de(raiz));
        self.git_consultado = None;
        guardar_aprobados(&self.aprobados)
    }

    fn vista_git(&mut self, ui: &mut egui::Ui, paleta: &Paleta) -> Option<Salida> {
        let git = Arc::clone(&self.git);
        let actual = git.lock().ok()?;
        let Some(resultado) = actual.as_ref() else {
            ui.weak(if self.git_consultado.is_some() {
                "Consultando git…"
            } else {
                "Elige una terminal para ver su repositorio."
            });
            return None;
        };
        let estado = match resultado {
            git::Resultado::SinGit => {
                ui.weak("No se encontró el programa git en el PATH.");
                return None;
            }
            git::Resultado::SinRepositorio => {
                ui.weak("La carpeta de este panel no es un repositorio git.");
                return None;
            }
            git::Resultado::CarpetaDeRed => {
                ui.weak("Por seguridad no se consultan carpetas de red. Asígnale una letra de unidad para ver su estado.");
                return None;
            }
            git::Resultado::SinConfianza(raiz) => {
                ui.label("¿Confías en este repositorio?");
                ui.weak(raiz.to_string_lossy());
                ui.add_space(4.0);
                ui.weak("Su configuración puede ejecutar programas cuando se consulta con git. Aprueba solo los tuyos o los que conozcas.");
                ui.add_space(4.0);
                return ui
                    .button("Confiar y mostrar")
                    .clicked()
                    .then(|| Salida::Confiar(raiz.clone()));
            }
            git::Resultado::Repositorio(estado) => estado,
        };
        let mut salida = None;
        ui.horizontal(|ui| {
            let rama = egui::RichText::new(format!(
                "{}  {}",
                egui_phosphor::regular::GIT_BRANCH,
                estado.rama
            ));
            ui.add(egui::Label::new(rama.color(paleta.primario).strong()).truncate());
            for (icono, cantidad, ayuda) in [
                (
                    egui_phosphor::regular::ARROW_UP,
                    estado.adelante,
                    "Commits sin subir",
                ),
                (
                    egui_phosphor::regular::ARROW_DOWN,
                    estado.atras,
                    "Commits sin bajar",
                ),
            ] {
                if cantidad > 0 {
                    ui.colored_label(paleta.advertencia, format!("{icono} {cantidad}"))
                        .on_hover_text(ayuda);
                }
            }
        });
        ui.add_space(8.0);
        if estado.cambios.is_empty() {
            ui.weak("Sin cambios pendientes");
        } else {
            ui.weak(format!("Cambios pendientes ({})", estado.cambios.len()));
        }
        ui.spacing_mut().item_spacing.y = 2.0;
        if let Some(cambio) = lista_de_cambios(ui, paleta, &estado.cambios) {
            salida = self.abrir_cambio(ui.ctx(), &estado.raiz, git::Contra::Pendiente, cambio);
        }
        ui.add_space(8.0);
        ui.separator();
        if estado.commits.is_empty() {
            ui.weak("Aún no hay commits.");
            return salida;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let filas = arbol_git::repartir(&estado.commits);
        let ancho = arbol_git::ancho_del_arbol(&filas);
        for (commit, fila) in estado.commits.iter().zip(&filas) {
            let abierto = self
                .detalle
                .as_ref()
                .is_some_and(|(h, _)| *h == commit.hash);
            let resp = arbol_git::fila(ui, paleta, commit, fila, ancho, abierto)
                .on_hover_text(&commit.asunto);
            if resp.clicked() {
                self.detalle = (!abierto).then(|| {
                    let (raiz, hash) = (estado.raiz.clone(), commit.hash.clone());
                    let consulta = Consulta::nueva(ui.ctx(), move || git::detalle(&raiz, &hash));
                    (commit.hash.clone(), consulta)
                });
            }
            if !abierto {
                continue;
            }
            let mut elegido = None;
            let zona = ui
                .horizontal(|ui| {
                    ui.add_space(ancho + 8.0);
                    ui.vertical(|ui| {
                        ui.add_space(4.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if let Some((_, consulta)) = &mut self.detalle {
                            elegido = detalle_de_commit(ui, paleta, consulta.revisar());
                        }
                        if ui
                            .button(format!("{}  Copiar hash", egui_phosphor::regular::COPY))
                            .clicked()
                        {
                            salida = Some(Salida::Copiar(commit.hash.clone()));
                        }
                        ui.add_space(8.0);
                    });
                })
                .response
                .rect;
            arbol_git::continuar(ui, paleta, fila, zona);
            if let Some(ruta) = elegido {
                self.abrir_diferencia(
                    ui.ctx(),
                    &estado.raiz,
                    git::Contra::Commit(commit.hash.clone()),
                    &ruta,
                );
            }
        }
        salida
    }

    /// Abre las diferencias de un archivo cambiado, o el archivo si es nuevo.
    fn abrir_cambio(
        &mut self,
        ctx: &egui::Context,
        raiz: &Path,
        contra: git::Contra,
        cambio: &git::Cambio,
    ) -> Option<Salida> {
        if cambio.estado != '?' {
            self.abrir_diferencia(ctx, raiz, contra, &cambio.ruta);
            return None;
        }
        let ruta = raiz.join(&cambio.ruta);
        (!enlaces::es_de_red(&ruta) && ruta.is_file()).then_some(Salida::Abrir(Destino::Archivo {
            ruta,
            linea: None,
            columna: None,
        }))
    }

    fn abrir_diferencia(
        &mut self,
        ctx: &egui::Context,
        raiz: &Path,
        contra: git::Contra,
        ruta: &str,
    ) {
        let origen = match &contra {
            git::Contra::Commit(hash) => hash.chars().take(7).collect(),
            git::Contra::Pendiente => "cambios pendientes".to_owned(),
            git::Contra::Desde(_) => "cambios durante el agente".to_owned(),
        };
        let (raiz, archivo) = (raiz.to_owned(), ruta.to_owned());
        self.diferencia = Some(Diferencia {
            titulo: format!("{ruta} · {origen}"),
            lineas: Consulta::nueva(ctx, move || git::diferencia(&raiz, &contra, &archivo)),
        });
    }

    /// Repositorios aprobados, para consultarlos desde fuera del panel.
    pub fn aprobados(&self) -> &HashSet<String> {
        &self.aprobados
    }

    pub fn ver_agentes(&mut self) {
        self.visible = true;
        self.vista = Vista::Agentes;
    }

    /// Bandeja: los agentes de todas las ventanas, primero los que te esperan, y los cambios del
    /// que tiene el foco.
    fn agentes(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        filas: &[FilaSesion],
        otras: &[FilaSesion],
        enfocado: Option<(&mut Agente, String)>,
    ) -> Option<Salida> {
        let mut salida = None;
        let mut agentes: Vec<(&FilaSesion, bool)> = filas
            .iter()
            .filter(|f| f.agente.is_some())
            .map(|f| (f, false))
            .chain(otras.iter().map(|f| (f, true)))
            .collect();
        if agentes.is_empty() {
            ui.label("No hay agentes en marcha.");
            ui.add_space(4.0);
            ui.weak("Abre Claude, Codex, OpenCode u otro en una terminal y aparecerá aquí.");
            return None;
        }
        agentes.sort_by_key(|(f, _)| f.urgencia());
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut grupo = None;
        for (fila, de_otra) in agentes {
            let espera = fila.te_espera();
            if grupo != Some(espera) {
                ui.add_space(if grupo.is_some() { 12.0 } else { 0.0 });
                ui.weak(if espera { "Te esperan" } else { "Los demás" });
                ui.add_space(6.0);
                grupo = Some(espera);
            } else {
                ui.add_space(6.0);
            }
            let resp = tarjeta(ui, paleta, fila);
            let resp = if de_otra {
                resp.on_hover_text("Está en otra ventana")
            } else {
                resp
            };
            if resp.clicked() {
                salida = Some(Salida::Ir(fila.panel));
            }
        }
        let activa = filas.iter().find(|f| f.activa && f.agente.is_some());
        if let (Some(fila), Some((agente, carpeta))) = (activa, enfocado) {
            ui.add_space(14.0);
            ui.separator();
            let revisado = self.revision(ui, paleta, fila.panel, agente, &carpeta);
            salida = salida.or(revisado);
        }
        salida
    }

    /// Lo que cambió en el repositorio desde que empezó el agente del panel con foco.
    fn revision(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        panel: usize,
        agente: &mut Agente,
        carpeta: &str,
    ) -> Option<Salida> {
        const CADA: Duration = Duration::from_secs(3);
        let titulo = match agente.cuenta {
            Cuenta::Inicio => format!("Cambios desde que empezó {}", agente.nombre),
            Cuenta::Revision => "Cambios desde tu revisión".to_owned(),
            Cuenta::Seguimiento => "Cambios desde que los sigues".to_owned(),
        };
        ui.add_space(6.0);
        ui.label(egui::RichText::new(titulo).color(paleta.texto))
            .on_hover_text(
                "Todo lo que cambió en el repositorio en ese tiempo, también lo que hayas \
                 cambiado tú u otro agente.",
            );
        ui.add_space(2.0);
        ui.weak(match arbol_git::hace(agente.desde.elapsed().as_secs()) {
            tiempo if tiempo == "ahora" => "Hace menos de un minuto".to_owned(),
            tiempo => format!("Hace {tiempo}"),
        });
        ui.add_space(6.0);
        let base = match agente.base.as_mut().map(Consulta::revisar) {
            Some(Some(Some(base))) => Arc::clone(base),
            Some(None) => {
                ui.weak("Consultando git…");
                return None;
            }
            Some(Some(None)) | None => {
                return match git::repositorio_de(carpeta, &self.aprobados) {
                    None => {
                        ui.weak("Esta carpeta no es un repositorio git.");
                        None
                    }
                    Some((raiz, false)) => {
                        ui.weak(format!("Para ver sus cambios, confía en {}. La configuración de un repositorio puede ejecutar programas.", raiz.display()));
                        ui.add_space(4.0);
                        ui.button("Confiar y seguir cambios")
                            .clicked()
                            .then_some(Salida::Confiar(raiz))
                    }
                    Some((_, true)) => ui
                        .button("Seguir cambios desde ahora")
                        .clicked()
                        .then_some(Salida::MarcarRevisado(panel)),
                };
            }
        };
        let revision = match &mut self.revision {
            Some(r) if r.panel == panel => r,
            otra => otra.insert(Revision {
                panel,
                pedida: None,
                consulta: None,
                cambios: None,
            }),
        };
        if let Some(cambios) = revision.consulta.as_mut().and_then(Consulta::tomar) {
            // Si falló, se queda lo anterior y se vuelve a intentar.
            revision.cambios = cambios.or(revision.cambios.take());
            revision.consulta = None;
        }
        // En un repositorio grande una consulta puede tardar más que la pausa: no se pisa.
        if revision.consulta.is_none() && revision.pedida.is_none_or(|p| p.elapsed() >= CADA) {
            let base = Arc::clone(&base);
            revision.pedida = Some(Instant::now());
            revision.consulta = Some(Consulta::nueva(ui.ctx(), move || git::cambios_desde(&base)));
        }
        let Some(cambios) = revision.cambios.take() else {
            ui.weak("Consultando git…");
            return None;
        };
        let mut salida = None;
        if cambios.is_empty() {
            ui.weak("Todavía no cambió ningún archivo.");
        } else {
            let (mas, menos) = cambios
                .iter()
                .filter_map(|c| c.lineas)
                .fold((0, 0), |(a, b), (mas, menos)| (a + mas, b + menos));
            let archivos = match cambios.len() {
                1 => "1 archivo".to_owned(),
                n => format!("{n} archivos"),
            };
            ui.weak(format!("{archivos} · +{mas} −{menos}"));
            ui.add_space(4.0);
            if let Some(cambio) = lista_de_cambios(ui, paleta, &cambios) {
                let contra = git::Contra::Desde(Arc::clone(&base));
                salida = self.abrir_cambio(ui.ctx(), &base.raiz, contra, cambio);
            }
            ui.add_space(8.0);
            if ui
                .button(format!(
                    "{}  Marcar como revisado",
                    egui_phosphor::regular::CHECK
                ))
                .on_hover_text("Vacía esta lista: desde ahora solo verás lo que cambie después. No toca tus archivos.")
                .clicked()
            {
                salida = Some(Salida::MarcarRevisado(panel));
            }
        }
        if let Some(revision) = &mut self.revision {
            revision.cambios = Some(cambios);
        }
        salida
    }

    /// Olvida los cambios que se muestran: la base es otra.
    pub fn olvidar_revision(&mut self) {
        self.revision = None;
    }

    /// Prueba en segundo plano si el servidor del perfil acepta conexiones en su puerto.
    fn sondear(&mut self, ctx: &egui::Context, perfil: &Perfil) {
        if let Some(cuando) = self.sondeado.get(&perfil.nombre)
            && cuando.elapsed() < REPRUEBA
        {
            return;
        }
        let Some((maquina, puerto)) = ssh::destino_de_perfil(&perfil.argumentos) else {
            return;
        };
        self.sondeado.insert(perfil.nombre.clone(), Instant::now());
        let nombre = perfil.nombre.clone();
        let estados = Arc::clone(&self.alcance);
        let (ctx, ventana) = (ctx.clone(), ctx.viewport_id());
        if let Ok(mut e) = estados.lock() {
            e.entry(nombre.clone()).or_insert(Alcance::Probando);
        }
        std::thread::spawn(move || {
            let responde = (maquina.as_str(), puerto)
                .to_socket_addrs()
                .ok()
                .and_then(|mut dirs| dirs.next())
                .is_some_and(|dir| TcpStream::connect_timeout(&dir, ESPERA_CONEXION).is_ok());
            if let Ok(mut e) = estados.lock() {
                let nuevo = if responde {
                    Alcance::Responde
                } else {
                    Alcance::NoResponde
                };
                e.insert(nombre, nuevo);
            }
            ctx.request_repaint_of(ventana);
        });
    }

    fn perfiles(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        perfiles: &[Perfil],
    ) -> Option<Salida> {
        let mut salida = None;
        let ctx = ui.ctx().clone();
        ui.weak("Clic para abrir una pestaña nueva con ese perfil.");
        for nombre in ["Terminales", "Servidores SSH", "Telnet y serie"] {
            let ssh_grupo = nombre == "Servidores SSH";
            let grupo: Vec<&Perfil> = perfiles
                .iter()
                .filter(|p| nombre == nombre_de_grupo(p))
                .collect();
            if grupo.is_empty() {
                continue;
            }
            ui.add_space(8.0);
            ui.weak(nombre);
            for perfil in grupo {
                if ssh_grupo {
                    self.sondear(&ctx, perfil);
                }
                ui.horizontal(|ui| {
                    if ssh_grupo {
                        let estado = self
                            .alcance
                            .lock()
                            .ok()
                            .and_then(|e| e.get(&perfil.nombre).copied());
                        let (color, ayuda) = match estado {
                            Some(Alcance::Responde) => (paleta.exito, "Responde"),
                            Some(Alcance::NoResponde) => (paleta.peligro, "No responde"),
                            _ => (paleta.texto_tenue, "Comprobando…"),
                        };
                        let (rect, resp) =
                            ui.allocate_exact_size(egui::vec2(10.0, 18.0), egui::Sense::hover());
                        ui.painter().circle_filled(rect.center(), 4.0, color);
                        resp.on_hover_text(ayuda);
                    }
                    let texto = format!("{}  {}", super::icono_de(perfil), perfil.nombre);
                    if ui.selectable_label(false, texto).clicked() {
                        salida = Some(Salida::NuevaPestana(perfil.clone()));
                    }
                });
            }
        }
        if perfiles.iter().any(Perfil::es_ssh) {
            ctx.request_repaint_after(REPRUEBA);
        }
        salida
    }

    fn archivos(&self, ui: &mut egui::Ui, paleta: &Paleta) -> Option<Salida> {
        if self.archivos.is_empty() {
            ui.weak("Aún no hay rutas de archivos en la salida de este panel.");
            return None;
        }
        let mut salida = None;
        ui.weak("Más recientes primero. Clic para abrir.");
        ui.spacing_mut().item_spacing.y = 2.0;
        for archivo in &self.archivos {
            let respuesta =
                fila_de_ruta(ui, paleta, archivo).on_hover_text(archivo.ruta.to_string_lossy());
            if respuesta.clicked() {
                salida = Some(Salida::Abrir(Destino::Archivo {
                    ruta: archivo.ruta.clone(),
                    linea: archivo.linea,
                    columna: archivo.columna,
                }));
            }
        }
        salida
    }
}

/// Fila clicable de una ruta: el nombre y, debajo, el final de su carpeta.
fn fila_de_ruta(ui: &mut egui::Ui, paleta: &Paleta, archivo: &Archivo) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::CLICK);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let pintor = ui.painter_at(rect);
    if resp.hovered() {
        pintor.rect_filled(rect, 4.0, paleta.superficie_2);
    }
    pintor.text(
        rect.min + egui::vec2(6.0, 12.0),
        egui::Align2::LEFT_CENTER,
        egui_phosphor::regular::FILE,
        egui::FontId::proportional(14.0),
        paleta.texto_tenue,
    );
    let x = rect.min.x + 26.0;
    let ancho = rect.max.x - 6.0 - x;
    let nombre = recortado(ui, &archivo.nombre, 13.0, paleta.texto, ancho);
    pintor.galley(egui::pos2(x, rect.min.y + 4.0), nombre, paleta.texto);
    let color = paleta.texto_tenue;
    let carpeta = final_de_carpeta(&archivo.carpeta, |texto| {
        recortado(ui, texto, 11.0, color, f32::INFINITY).size().x <= ancho
    });
    let carpeta = recortado(ui, &carpeta, 11.0, color, ancho);
    pintor.galley(egui::pos2(x, rect.min.y + 22.0), carpeta, color);
    resp
}

/// Quita carpetas del inicio hasta que `cabe`: `…\interfaz\visor`. Lo que distingue a una ruta
/// está al final.
fn final_de_carpeta(carpeta: &str, cabe: impl Fn(&str) -> bool) -> String {
    let separador = std::path::MAIN_SEPARATOR;
    let completa = carpeta.replace('/', std::path::MAIN_SEPARATOR_STR);
    if cabe(&completa) {
        return completa;
    }
    let mut resto = completa.as_str();
    let mut corta = completa.clone();
    while let Some((_, siguiente)) = resto.split_once(separador) {
        resto = siguiente;
        corta = format!("…{separador}{resto}");
        if cabe(&corta) {
            break;
        }
    }
    corta
}

/// Archivos cambiados. Devuelve el que se eligió.
fn lista_de_cambios<'a>(
    ui: &mut egui::Ui,
    paleta: &Paleta,
    cambios: &'a [git::Cambio],
) -> Option<&'a git::Cambio> {
    let mut elegido = None;
    ui.spacing_mut().item_spacing.y = 2.0;
    for cambio in cambios {
        let (color, ayuda) = match cambio.estado {
            'M' => (paleta.advertencia, "Modificado"),
            'A' => (paleta.exito, "Agregado"),
            '?' => (paleta.exito, "Nuevo, sin seguimiento"),
            'D' => (paleta.peligro, "Borrado"),
            'U' => (paleta.peligro, "En conflicto"),
            'R' => (paleta.info, "Renombrado"),
            _ => (paleta.info, "Cambiado"),
        };
        let resp = fila_de_archivo(
            ui,
            paleta,
            Some((cambio.estado, color)),
            &cambio.ruta,
            cambio.lineas,
        )
        .on_hover_text(format!("{ayuda} · {}", cambio.ruta));
        if resp.clicked() {
            elegido = Some(cambio);
        }
    }
    elegido
}

/// Autor, mensaje y archivos de un commit. Devuelve el archivo que se eligió.
fn detalle_de_commit(
    ui: &mut egui::Ui,
    paleta: &Paleta,
    detalle: Option<&Option<git::DetalleCommit>>,
) -> Option<String> {
    let detalle = match detalle {
        None => {
            ui.weak("Consultando git…");
            return None;
        }
        Some(None) => {
            ui.weak("No se pudo leer este commit.");
            return None;
        }
        Some(Some(detalle)) => detalle,
    };
    ui.weak(&detalle.autor);
    if !detalle.mensaje.is_empty() {
        ui.add(egui::Label::new(&detalle.mensaje).wrap());
    }
    let mut elegido = None;
    for archivo in &detalle.archivos {
        let resp = fila_de_archivo(ui, paleta, None, &archivo.ruta, archivo.lineas)
            .on_hover_text(&archivo.ruta);
        if resp.clicked() {
            elegido = Some(archivo.ruta.clone());
        }
    }
    elegido
}

/// Fila clicable de un archivo: estado, nombre, carpeta y `+12 −3`.
fn fila_de_archivo(
    ui: &mut egui::Ui,
    paleta: &Paleta,
    estado: Option<(char, egui::Color32)>,
    ruta: &str,
    lineas: Option<(u32, u32)>,
) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::CLICK);
    let pintor = ui.painter_at(rect);
    if resp.hovered() {
        pintor.rect_filled(rect, 4.0, paleta.superficie_2);
    }
    let mut x = rect.min.x + 6.0;
    if let Some((letra, color)) = estado {
        pintor.text(
            egui::pos2(x + 5.0, rect.center().y),
            egui::Align2::CENTER_CENTER,
            letra,
            egui::FontId::monospace(12.0),
            color,
        );
        x += 18.0;
    }
    let mut derecha = rect.max.x - 6.0;
    if let Some((mas, menos)) = lineas {
        for (texto, color) in [
            (format!("−{menos}"), paleta.peligro),
            (format!("+{mas}"), paleta.exito),
        ] {
            let zona = pintor.text(
                egui::pos2(derecha, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                texto,
                egui::FontId::proportional(11.0),
                color,
            );
            derecha = zona.min.x - 5.0;
        }
    }
    let limpia = ruta.trim_end_matches('/');
    let (carpeta, nombre) = limpia.rsplit_once('/').unwrap_or(("", limpia));
    let nombre = recortado(ui, nombre, 13.0, paleta.texto, derecha - x);
    let fin = x + nombre.size().x + 6.0;
    let y = rect.center().y - nombre.size().y / 2.0;
    pintor.galley(egui::pos2(x, y), nombre, paleta.texto);
    if derecha - fin > 24.0 {
        let carpeta = recortado(ui, carpeta, 11.0, paleta.texto_tenue, derecha - fin);
        let y = rect.center().y - carpeta.size().y / 2.0;
        pintor.galley(egui::pos2(fin, y), carpeta, paleta.texto_tenue);
    }
    resp
}

/// Una tarjeta por panel; las de una misma pestaña van juntas.
fn sesiones(ui: &mut egui::Ui, paleta: &Paleta, filas: &[FilaSesion]) -> Option<Salida> {
    let mut salida = None;
    let mut anterior = None;
    ui.spacing_mut().item_spacing.y = 0.0;
    for fila in filas {
        if let Some(pestana) = anterior {
            ui.add_space(if pestana == fila.pestana { 2.0 } else { 8.0 });
        }
        anterior = Some(fila.pestana);
        if tarjeta(ui, paleta, fila).clicked() {
            salida = Some(Salida::Ir(fila.panel));
        }
    }
    salida
}

/// Los últimos avisos, incluidos los que no se llegaron a ver en la esquina de la pantalla.
fn lista_de_avisos(ui: &mut egui::Ui, paleta: &Paleta) -> Option<Salida> {
    let pasados = avisos::ver_historial();
    if pasados.is_empty() {
        ui.label("Sin avisos.");
        ui.add_space(4.0);
        ui.weak(
            "Aquí quedan los de agentes, comandos largos y programas que parecen peligrosos, \
             hasta que cierres Krust.",
        );
        return None;
    }
    if ui.button("Borrar todos").clicked() {
        avisos::vaciar_historial();
    }
    let mut salida = None;
    for (n, aviso) in pasados.iter().enumerate() {
        ui.add_space(6.0);
        let (icono, color) = if aviso.de_riesgo {
            (egui_phosphor::regular::WARNING, paleta.advertencia)
        } else {
            (egui_phosphor::regular::BELL, paleta.primario)
        };
        let marco = egui::Frame::new()
            .stroke(egui::Stroke::new(1.0, paleta.borde))
            .corner_radius(6.0)
            .inner_margin(8.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.colored_label(color, icono);
                    ui.add(egui::Label::new(&aviso.titulo).truncate().selectable(false));
                });
                let texto = egui::RichText::new(&aviso.texto)
                    .size(12.0)
                    .color(paleta.texto_tenue);
                ui.add(egui::Label::new(texto).wrap().selectable(false));
                let hace = arbol_git::hace(aviso.cuando.elapsed().as_secs());
                let hace = egui::RichText::new(hace)
                    .size(11.0)
                    .color(paleta.texto_tenue);
                ui.add(egui::Label::new(hace).selectable(false));
            });
        let resp = ui
            .interact(
                marco.response.rect,
                ui.scope_id().with(("aviso", n)),
                egui::Sense::CLICK,
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Ir a su terminal");
        if resp.clicked() {
            salida = Some(Salida::Ir(aviso.panel));
        }
    }
    salida
}

fn tarjeta(ui: &mut egui::Ui, paleta: &Paleta, fila: &FilaSesion) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 48.0), egui::Sense::CLICK);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let pintor = ui.painter_at(rect);
    let (fondo, borde) = if fila.activa {
        (paleta.primario_suave, paleta.primario)
    } else if resp.hovered() {
        (paleta.superficie_2, paleta.borde)
    } else {
        (egui::Color32::TRANSPARENT, paleta.borde)
    };
    pintor.rect(
        rect,
        6.0,
        fondo,
        egui::Stroke::new(1.0, borde),
        egui::StrokeKind::Inside,
    );
    let (icono, color_icono) = if fila.agente.is_some() {
        (egui_phosphor::regular::SPARKLE, paleta.primario)
    } else if fila.activa {
        (fila.icono, paleta.primario)
    } else {
        (fila.icono, paleta.texto_tenue)
    };
    pintor.text(
        egui::pos2(rect.min.x + 20.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        icono,
        egui::FontId::proportional(20.0),
        color_icono,
    );

    let (accion, color) = match fila.estado {
        Estado::Quieta if fila.agente.is_some() => ("en espera", None),
        Estado::Quieta => ("", None),
        Estado::Escribiendo => ("trabajando", Some(paleta.info)),
        Estado::Lista => ("listo", Some(paleta.exito)),
        Estado::Campana => ("aviso", Some(paleta.advertencia)),
        Estado::PidePermiso => ("pide permiso", Some(paleta.advertencia)),
    };
    let izquierda = rect.min.x + 38.0;
    let mut derecha = rect.max.x - 10.0;
    // El tiempo solo dice algo cuando la sesión lleva un rato en silencio.
    if fila.inactiva >= Duration::from_secs(60) && fila.estado != Estado::Escribiendo {
        let zona = pintor.text(
            egui::pos2(derecha, rect.min.y + 15.0),
            egui::Align2::RIGHT_CENTER,
            arbol_git::hace(fila.inactiva.as_secs()),
            egui::FontId::proportional(11.0),
            paleta.texto_tenue,
        );
        derecha = zona.min.x - 6.0;
    }
    if let Some(color) = color {
        pintor.circle_filled(egui::pos2(derecha - 4.0, rect.min.y + 15.0), 4.0, color);
        derecha -= 14.0;
    }
    let titulo = recortado(ui, &fila.titulo, 14.0, paleta.texto, derecha - izquierda);
    pintor.galley(
        egui::pos2(izquierda, rect.min.y + 15.0 - titulo.size().y / 2.0),
        titulo,
        paleta.texto,
    );

    let mut partes = Vec::new();
    let quien = fila.agente.unwrap_or_default();
    let que = format!("{quien} {accion}");
    if !que.trim().is_empty() {
        partes.push(que.trim().to_owned());
    }
    if !fila.lugar.is_empty() {
        partes.push(if fila.en_rama {
            format!("{} {}", egui_phosphor::regular::GIT_BRANCH, fila.lugar)
        } else {
            fila.lugar.clone()
        });
    }
    let color = color.unwrap_or(paleta.texto_tenue);
    // El estado va primero para que, en un panel angosto, lo que se corte sea la rama.
    let mut x = izquierda;
    for (n, parte) in partes.iter().enumerate() {
        let color = if n == 0 && !accion.is_empty() {
            color
        } else {
            paleta.texto_tenue
        };
        let texto = if n == 0 {
            parte.clone()
        } else {
            format!("·  {parte}")
        };
        let texto = recortado(ui, &texto, 12.0, color, rect.max.x - 10.0 - x);
        let ancho = texto.size().x;
        pintor.galley(
            egui::pos2(x, rect.min.y + 33.0 - texto.size().y / 2.0),
            texto,
            color,
        );
        x += ancho + 6.0;
    }
    resp
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lista_los_archivos_existentes_mencionados_en_la_salida() {
        let carpeta = std::env::temp_dir();
        let existente = carpeta.join("krust_lateral_prueba.rs");
        std::fs::write(&existente, "fn main() {}").unwrap();

        let mut grilla = Grilla::nueva(80, 6);
        for linea in [
            "editando krust_lateral_prueba.rs:12:3",
            "y tambien no_existe_jamas.rs y https://ejemplo.com",
            "otra vez krust_lateral_prueba.rs",
        ] {
            for c in linea.chars() {
                grilla.poner_caracter(c);
            }
            grilla.cursor.0 = 0;
            grilla.salto_linea();
        }
        grilla.directorio = carpeta.to_string_lossy().into_owned();

        let mut lateral = Lateral::nuevo(true);
        lateral.vista = Vista::Archivos;
        lateral.refrescar(&egui::Context::default(), 1, &grilla, "");
        assert_eq!(
            lateral.archivos.len(),
            1,
            "sin repetidos, sin inexistentes ni URLs"
        );
        assert_eq!(lateral.archivos[0].nombre, "krust_lateral_prueba.rs");
        // La mención más reciente es la de abajo, que no trae línea.
        assert_eq!(lateral.archivos[0].linea, None);
        std::fs::remove_file(existente).ok();
    }
}
