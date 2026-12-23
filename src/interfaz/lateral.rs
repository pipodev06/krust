//! Panel lateral: lista de sesiones (con el estado de los agentes que corren en ellas) y las
//! rutas de archivo que han aparecido en la salida del panel con foco.

use std::collections::{HashMap, HashSet};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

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
    Archivos,
    Git,
    Perfiles,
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
pub struct FilaSesion {
    pub pestana: usize,
    pub panel: usize,
    pub titulo: String,
    pub icono: &'static str,
    pub agente: bool,
    pub estado: Estado,
    pub activa: bool,
}

/// Lo que el usuario pidió en el panel lateral.
pub enum Salida {
    Ir {
        pestana: usize,
        panel: usize,
    },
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
        }
    }

    /// Vuelve a buscar rutas en la salida del panel `id` si pasó el tiempo o cambió el panel.
    pub fn refrescar(&mut self, ctx: &egui::Context, id: usize, grilla: &Grilla) {
        if self.vista == Vista::Git {
            self.consultar_git(ctx, &grilla.directorio);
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
        perfiles: &[Perfil],
    ) -> Option<Salida> {
        let mut salida = None;
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (vista, texto) in [
                (
                    Vista::Sesiones,
                    format!("{}  Sesiones", egui_phosphor::regular::TREE_STRUCTURE),
                ),
                (
                    Vista::Archivos,
                    format!("{}  Archivos", egui_phosphor::regular::FILE_CODE),
                ),
                (
                    Vista::Git,
                    format!("{}  Git", egui_phosphor::regular::GIT_BRANCH),
                ),
                (
                    Vista::Perfiles,
                    format!("{}  Perfiles", egui_phosphor::regular::GLOBE),
                ),
            ] {
                if ui.selectable_label(self.vista == vista, texto).clicked() {
                    self.vista = vista;
                    self.calculado = None;
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| match self.vista {
                Vista::Sesiones => {
                    if let Some(s) = sesiones(ui, paleta, filas) {
                        salida = Some(s);
                    }
                }
                Vista::Archivos => {
                    if let Some(s) = self.archivos(ui) {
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
            });
        salida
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

    fn vista_git(&self, ui: &mut egui::Ui, paleta: &Paleta) -> Option<Salida> {
        let actual = self.git.lock().ok()?;
        let Some(resultado) = actual.as_ref() else {
            ui.weak("Consultando git…");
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
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                paleta.primario,
                format!("{}  {}", egui_phosphor::regular::GIT_BRANCH, estado.rama),
            );
            if estado.adelante > 0 {
                ui.weak(format!(
                    "{}{}",
                    egui_phosphor::regular::ARROW_UP,
                    estado.adelante
                ));
            }
            if estado.atras > 0 {
                ui.weak(format!(
                    "{}{}",
                    egui_phosphor::regular::ARROW_DOWN,
                    estado.atras
                ));
            }
        });
        ui.add_space(8.0);
        if estado.cambios.is_empty() {
            ui.weak("Sin cambios pendientes.");
        } else {
            ui.weak(format!("Cambios ({})", estado.cambios.len()));
            for cambio in &estado.cambios {
                let color = match cambio.estado {
                    'M' => paleta.advertencia,
                    'A' | '?' => paleta.exito,
                    'D' | 'U' => paleta.peligro,
                    _ => paleta.info,
                };
                let ruta = estado.raiz.join(&cambio.ruta);
                ui.horizontal(|ui| {
                    ui.colored_label(color, cambio.estado.to_string());
                    let fila = ui
                        .selectable_label(false, &cambio.ruta)
                        .on_hover_text(ruta.to_string_lossy());
                    if fila.clicked() && !enlaces::es_de_red(&ruta) && ruta.is_file() {
                        salida = Some(Salida::Abrir(Destino::Archivo {
                            ruta,
                            linea: None,
                            columna: None,
                        }));
                    }
                });
            }
        }
        ui.add_space(12.0);
        if estado.commits.is_empty() {
            ui.weak("Aún no hay commits.");
        } else {
            ui.weak("Últimos commits. Clic copia el hash.");
            for commit in &estado.commits {
                let fila = ui
                    .selectable_label(
                        false,
                        format!("{}  {}", egui_phosphor::regular::GIT_COMMIT, commit.asunto),
                    )
                    .on_hover_text(format!("{} · {}", commit.hash, commit.hace));
                if fila.clicked() {
                    salida = Some(Salida::Copiar(commit.hash.clone()));
                }
                ui.weak(format!("{} · {}", commit.hash, commit.hace));
                ui.add_space(2.0);
            }
        }
        salida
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
        for ssh_grupo in [false, true] {
            let grupo: Vec<&Perfil> = perfiles
                .iter()
                .filter(|p| p.es_ssh() == ssh_grupo)
                .collect();
            if grupo.is_empty() {
                continue;
            }
            ui.add_space(8.0);
            ui.weak(if ssh_grupo {
                "Servidores SSH"
            } else {
                "Terminales"
            });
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

    fn archivos(&self, ui: &mut egui::Ui) -> Option<Salida> {
        if self.archivos.is_empty() {
            ui.weak("Aún no hay rutas de archivos en la salida de este panel.");
            return None;
        }
        let mut salida = None;
        ui.weak("Más recientes primero. Clic para abrir.");
        ui.add_space(4.0);
        for archivo in &self.archivos {
            let respuesta = ui
                .selectable_label(
                    false,
                    format!("{}  {}", egui_phosphor::regular::FILE, archivo.nombre),
                )
                .on_hover_text(archivo.ruta.to_string_lossy());
            ui.weak(&archivo.carpeta);
            if respuesta.clicked() {
                salida = Some(Salida::Abrir(Destino::Archivo {
                    ruta: archivo.ruta.clone(),
                    linea: archivo.linea,
                    columna: archivo.columna,
                }));
            }
            ui.add_space(2.0);
        }
        salida
    }
}

fn sesiones(ui: &mut egui::Ui, paleta: &Paleta, filas: &[FilaSesion]) -> Option<Salida> {
    let mut salida = None;
    let mut pestana_actual = None;
    for fila in filas {
        if pestana_actual != Some(fila.pestana) {
            pestana_actual = Some(fila.pestana);
            ui.add_space(6.0);
            ui.weak(format!("Pestaña {}", fila.pestana + 1));
        }
        ui.horizontal(|ui| {
            let respuesta =
                ui.selectable_label(fila.activa, format!("{}  {}", fila.icono, fila.titulo));
            if respuesta.clicked() {
                salida = Some(Salida::Ir {
                    pestana: fila.pestana,
                    panel: fila.panel,
                });
            }
            if fila.agente {
                ui.colored_label(
                    paleta.primario,
                    format!("{} Claude", egui_phosphor::regular::SPARKLE),
                );
            }
            let (texto, color) = match fila.estado {
                Estado::Quieta => ("", paleta.texto_tenue),
                Estado::Escribiendo => ("trabajando", paleta.texto_tenue),
                Estado::Lista => ("listo", paleta.exito),
                Estado::Campana => ("aviso", paleta.advertencia),
                Estado::PidePermiso => ("pide permiso", paleta.advertencia),
            };
            if !texto.is_empty() {
                ui.colored_label(color, texto);
            }
        });
    }
    salida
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
        lateral.refrescar(&egui::Context::default(), 1, &grilla);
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
