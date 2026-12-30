//! Panel lateral: sesiones, agentes, archivos, git y perfiles.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use unicode_width::UnicodeWidthChar;

use super::agentes::{Agente, Cuenta};
use super::arbol_git::{self, recortado};
use super::botones::{self, Boton};
use super::consulta::Consulta;
use super::enlaces::{self, Destino, Editor};
use super::explorador::Explorador;
use super::explorador_remoto::Remotos;
use super::git;
use super::servidores;
use super::tema::{self, Paleta};
use crate::configuracion::remoto::Archivo;
use crate::configuracion::servidores::{Servidor, nombre_de_llave};
use crate::configuracion::{
    AbrirPerfiles, Conexion, Configuracion, Perfil, VistaLateral as Vista, ssh,
};
use crate::terminal::grilla::Grilla;

/// Si un servidor SSH responde.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Alcance {
    Probando,
    Responde,
    NoResponde,
}

impl Alcance {
    fn texto(self) -> &'static str {
        match self {
            Self::Responde => "Responde",
            Self::NoResponde => "No responde",
            Self::Probando => "Comprobando",
        }
    }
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
    /// El archivo, si sigue existiendo en este equipo.
    ruta: Option<PathBuf>,
    lineas: Consulta<Vec<String>>,
    editores: Consulta<Vec<Editor>>,
}

fn nombre_de_grupo(perfil: &Perfil) -> &'static str {
    match perfil.es_remoto() {
        false => "Terminales",
        true if perfil.es_ssh() => "Servidores SSH",
        true => "Telnet y serie",
    }
}

/// Con más, cada panel queda muy chico.
const PANELES_POR_GRUPO: usize = 8;

/// Los perfiles por el grupo de su servidor, primero los que no tienen y luego por nombre.
fn por_grupo<'a>(
    perfiles: Vec<&'a Perfil>,
    configuracion: &Configuracion,
) -> BTreeMap<String, Vec<&'a Perfil>> {
    let mut grupos: BTreeMap<String, Vec<&Perfil>> = BTreeMap::new();
    for perfil in perfiles {
        let mut servidores = configuracion.servidores.iter();
        let suyo = servidores.find(|s| s.nombre == perfil.nombre && s.perfil() == *perfil);
        let grupo = suyo.map(|s| s.grupo.clone()).unwrap_or_default();
        grupos.entry(grupo).or_default().push(perfil);
    }
    grupos
}

/// Lo que el usuario pidió en el panel lateral.
pub enum Salida {
    /// Ir a un panel, que puede estar en otra ventana.
    Ir(usize),
    /// Contar los cambios del agente de ese panel desde ahora.
    MarcarRevisado(usize),
    Abrir(Destino),
    /// Un archivo del servidor, en el visor.
    VerRemoto(Archivo),
    /// Bajarlo a la carpeta de descargas.
    Descargar(Archivo),
    /// Algo que el usuario debe saber.
    Contar(String),
    /// Con el editor de Ajustes o el programa del sistema, no en el visor.
    AbrirFuera(Destino),
    /// Con el perfil que se eligió; ninguno al agregar.
    Servidor(servidores::Orden, Option<Perfil>),
    AbrirEn(Editor, PathBuf, Option<u32>),
    MostrarEnCarpeta(PathBuf),
    NuevaPestana(Perfil),
    /// Abrir todos, cada uno en su pestaña o en paneles de una sola.
    AbrirVarios {
        perfiles: Vec<Perfil>,
        en_paneles: bool,
    },
    /// En una ventana aparte, con permisos.
    ComoAdministrador(Perfil),
    /// Llevar la terminal con foco a esa carpeta.
    IrACarpeta(PathBuf),
    /// Una terminal nueva en esa carpeta.
    TerminalEn(PathBuf),
    /// Texto para el portapapeles (el hash de un commit).
    Copiar(String),
    /// Aprobar que se consulte git en ese repositorio.
    Confiar(PathBuf),
}

pub struct Lateral {
    pub visible: bool,
    vista: Vista,
    /// La abrió otra parte de Krust: se ve aunque el usuario la haya ocultado.
    de_paso: bool,
    pub explorador: Explorador,
    pub remotos: Remotos,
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
    /// Llevar el teclado a los botones de las vistas.
    pub tomar_teclado: bool,
    /// Se acaba de elegir una fila: el teclado es para ella.
    pub fila_elegida: bool,
    /// Nombre del perfil con el menú abierto, y si lo detectó Krust en el equipo.
    menu_de: Option<(String, bool)>,
    /// En las diferencias, el texto largo sigue en la línea siguiente.
    ajustar_lineas: bool,
    revision: Option<Revision>,
    /// Grupos de servidores que se ven cerrados.
    grupos_cerrados: HashSet<String>,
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
            de_paso: false,
            explorador: Explorador::default(),
            remotos: Remotos::default(),
            alcance: Arc::new(Mutex::new(HashMap::new())),
            sondeado: HashMap::new(),
            git: Arc::new(Mutex::new(None)),
            git_ocupado: Arc::new(AtomicBool::new(false)),
            git_consultado: None,
            aprobados: leer_aprobados(),
            detalle: None,
            diferencia: None,
            tomar_teclado: false,
            fila_elegida: false,
            menu_de: None,
            ajustar_lineas: true,
            revision: None,
            grupos_cerrados: HashSet::new(),
            ramas: HashMap::new(),
        }
    }

    pub fn muestra_archivos(&self) -> bool {
        self.visible && self.vista == Vista::Archivos
    }

    /// Pone al día la vista abierta con la carpeta de la terminal con foco.
    /// `inicial` es la carpeta en la que se abrió: vale mientras el shell no anuncie otra.
    pub fn refrescar(&mut self, ctx: &egui::Context, grilla: &Grilla, inicial: &str) {
        if self.vista == Vista::Git {
            let anunciada = grilla.directorio.as_str();
            let carpeta = if anunciada.is_empty() {
                inicial
            } else {
                anunciada
            };
            self.consultar_git(ctx, carpeta);
        }
        if self.vista == Vista::Archivos {
            self.explorador.seguir(inicial);
            self.remotos.seguir(ctx, &grilla.directorio);
        }
    }

    /// Dibuja el contenido del panel; devuelve lo que el usuario eligió. La `configuracion`
    /// dice qué se puede hacer con cada perfil.
    pub fn mostrar(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        filas: &[FilaSesion],
        otras: &[FilaSesion],
        enfocado: Option<(&mut Agente, String)>,
        (perfiles, configuracion): (&[Perfil], &Configuracion),
    ) -> Option<Salida> {
        let mut salida = None;
        ui.add_space(6.0);
        let esperan = filas.iter().chain(otras).any(FilaSesion::te_espera);
        self.elegir_vista(ui, paleta, esperan, &configuracion.vistas_laterales);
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
                    // En una conexión SSH no hay carpeta de este equipo que mostrar.
                    let basta = self.remotos.mostrar(ui, paleta, &mut salida);
                    if !basta
                        && !(self.remotos.servidor.is_some() && self.explorador.sin_carpeta())
                        && let Some(s) = self.explorador.mostrar(ui, paleta)
                    {
                        salida = Some(s);
                    }
                }
                Vista::Git => {
                    if let Some(s) = self.vista_git(ui, paleta) {
                        salida = Some(s);
                    }
                }
                Vista::Perfiles => {
                    if let Some(s) = self.perfiles(ui, paleta, perfiles, configuracion) {
                        salida = Some(s);
                    }
                }
            });
        salida
    }

    /// Botones de las vistas, siempre en una fila que ocupa todo el ancho, con una línea entre ellos.
    /// Si no caben, solo la activa lleva texto.
    /// `esperan`: algún agente te espera.
    fn elegir_vista(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        esperan: bool,
        visibles: &[Vista],
    ) {
        let alto = ui.spacing().interact_size.y;
        let f = tema::escala(ui);
        let mut vistas: Vec<Vista> = visibles.to_vec();
        if !vistas.contains(&self.vista) {
            if self.de_paso {
                vistas.push(self.vista);
            } else {
                self.vista = vistas.first().copied().unwrap_or(Vista::Sesiones);
            }
        }
        let vistas: Vec<_> = vistas
            .into_iter()
            .map(|vista| (vista, icono_de(vista), vista.nombre()))
            .collect();
        let cuantas = vistas.len() as f32;
        // Las que hay entre los botones.
        let separaciones = 4.0 * (cuantas - 1.0);
        let anchos: Vec<f32> = vistas
            .iter()
            .map(|(_, _, nombre)| {
                recortado(ui, nombre, 13.0, paleta.texto, f32::INFINITY)
                    .size()
                    .x
                    + 42.0 * f
            })
            .collect();
        let ancho_total = ui.available_width();
        let todas = anchos.iter().sum::<f32>() + separaciones <= ancho_total;
        // En un panel angosto los demás botones se estrechan, y si aun así no caben, ninguno lleva
        // texto: si la fila midiera más que el panel, quedaría un hueco junto a la terminal.
        let de_la_activa = vistas
            .iter()
            .zip(&anchos)
            .find(|((vista, ..), _)| *vista == self.vista)
            .map_or(0.0, |(_, ancho)| *ancho);
        let resto = (ancho_total - de_la_activa - separaciones) / (cuantas - 1.0).max(1.0);
        let texto_en_activa = resto >= 26.0;
        let de_icono = if texto_en_activa {
            resto
        } else {
            ((ancho_total - separaciones) / cuantas).max(20.0)
        };
        // Lo que sobra se reparte: cada botón queda centrado en su parte.
        let sobra = if todas {
            (ancho_total - separaciones - anchos.iter().sum::<f32>()) / cuantas
        } else {
            0.0
        };
        let activo = vistas.iter().position(|(vista, ..)| *vista == self.vista);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (i, ((vista, icono, nombre), ancho)) in vistas.into_iter().zip(anchos).enumerate() {
                let activa = self.vista == vista;
                let con_texto = todas || (activa && texto_en_activa);
                let tam = egui::vec2(if con_texto { ancho + sobra } else { de_icono }, alto);
                let (rect, resp) = ui.allocate_exact_size(tam, egui::Sense::click());
                if activa && std::mem::take(&mut self.tomar_teclado) {
                    resp.request_focus();
                }
                tema::marcar_foco(ui, &resp);
                // Junto al activo ya separa su fondo.
                if i > 0 && activo != Some(i) && activo != Some(i - 1) {
                    ui.painter().vline(
                        rect.min.x - 2.0,
                        rect.shrink2(egui::vec2(0.0, 7.0)).y_range(),
                        egui::Stroke::new(1.0, paleta.borde),
                    );
                }
                let inicio = rect.center().x - ancho / 2.0;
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
                    inicio + 17.0 * f
                } else {
                    rect.center().x
                };
                ui.painter().text(
                    egui::pos2(x_icono, rect.center().y),
                    egui::Align2::CENTER_CENTER,
                    icono,
                    tema::letra(ui, 16.0),
                    color,
                );
                if vista == Vista::Agentes && esperan {
                    ui.painter().circle_filled(
                        egui::pos2(x_icono + 9.0, rect.min.y + 7.0),
                        3.5,
                        paleta.advertencia,
                    );
                }
                if con_texto {
                    ui.painter().text(
                        egui::pos2(inicio + 30.0 * f, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        nombre,
                        tema::letra(ui, 13.0),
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
                    self.de_paso = false;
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
    pub fn mostrar_diferencia(
        &mut self,
        ctx: &egui::Context,
        paleta: &Paleta,
        editor_propio: bool,
    ) -> Option<Salida> {
        let diferencia = self.diferencia.as_mut()?;
        let mut salida = None;
        // Con un menú abierto, Escape es para el menú.
        let con_menu = egui::Popup::is_any_open(ctx);
        let mut abierta = true;
        let area = ctx.content_rect().size();
        let tamano = egui::vec2((area.x * 0.7).max(400.0), (area.y * 0.7).max(180.0));
        // egui pinta el borde que se arrastra con el color del texto resaltado: aquí, en gris.
        let estilo = ctx.global_style();
        ctx.global_style_mut(|e| {
            let gris = egui::Stroke::new(1.0, paleta.texto_tenue);
            e.visuals.widgets.hovered.fg_stroke = gris;
            e.visuals.widgets.active.fg_stroke = gris;
        });
        tema::ventana(ctx, &diferencia.titulo)
            .id(egui::Id::unique("diferencia_de_git"))
            .open(&mut abierta)
            .default_size(tamano)
            .max_size(area - egui::vec2(40.0, 80.0))
            // Centrada con su esquina: con `pivot` en el centro, al cambiar de tamaño egui la mueve
            // según el del cuadro anterior y tiembla.
            .default_pos(ctx.content_rect().center() - tamano / 2.0)
            .show(ctx, |ui| {
                let ajustar = &mut self.ajustar_lineas;
                *ajustar ^= ui.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::Z));
                salida = franja_de_diferencia(ui, diferencia, ajustar, editor_propio);
                ui.separator();
                let ajustar = *ajustar;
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
                let columnas = if ajustar {
                    let fuente = egui::TextStyle::Monospace.resolve(ui.style());
                    let letra = ui
                        .painter()
                        .layout_no_wrap("0".repeat(20), fuente, paleta.texto);
                    (ui.available_width() / (letra.size().x / 20.0)) as usize
                } else {
                    usize::MAX
                };
                let filas = partir_lineas(lineas, columnas.max(20));
                // La barra de desplazamiento va en el margen: así el texto deja lo mismo a cada lado.
                const BARRA: f32 = 14.0;
                let zona = ui.available_rect_before_wrap();
                ui.allocate_rect(zona, egui::Sense::empty());
                let zona = zona.with_max_x(zona.max.x + BARRA);
                let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(zona));
                ui.set_clip_rect(ui.clip_rect().union(zona));
                egui::ScrollArea::new([!ajustar, true])
                    .id_salt(ajustar)
                    .auto_shrink([false, false])
                    .show_rows(ui, alto, filas.len(), |ui, rango| {
                        for (tipo, linea) in &filas[rango] {
                            let color = match tipo {
                                b'+' => paleta.exito,
                                b'-' => paleta.peligro,
                                b'@' => paleta.info,
                                _ => paleta.texto_tenue,
                            };
                            let texto = egui::RichText::new(*linea).monospace().color(color);
                            ui.add(egui::Label::new(texto).extend());
                        }
                    });
            });
        ctx.set_global_style(estilo);
        let escape = !con_menu && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        // El visor se abre debajo: la ventana lo taparía.
        if !abierta || escape || matches!(salida, Some(Salida::Abrir(_))) {
            self.diferencia = None;
        }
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

    fn vista_git(&mut self, ui: &mut egui::Ui, paleta: &Paleta) -> Option<Salida> {
        let git = Arc::clone(&self.git);
        let actual = git.lock().ok()?;
        let Some(resultado) = actual.as_ref() else {
            tema::nota_centrada(
                ui,
                if self.git_consultado.is_some() {
                    "Consultando git…"
                } else {
                    "Elige una terminal para ver su repositorio."
                },
            );
            return None;
        };
        let estado = match resultado {
            git::Resultado::SinGit => {
                tema::nota_centrada(ui, "No se encontró el programa git en el PATH.");
                return None;
            }
            git::Resultado::SinRepositorio => {
                tema::nota_centrada(ui, "Esta carpeta no es un repositorio git.");
                return None;
            }
            git::Resultado::CarpetaDeRed => {
                tema::nota_centrada(
                    ui,
                    "Por seguridad no se consultan carpetas de red. Asígnale una letra de unidad para ver su estado.",
                );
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
                        if Boton::nuevo(egui_phosphor::regular::COPY, "Copiar hash")
                            .mostrar(ui)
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
        let completa: PathBuf = raiz.join(ruta).components().collect();
        self.diferencia = Some(Diferencia {
            titulo: format!("{ruta} · {origen}"),
            ruta: (!enlaces::es_de_red(&completa) && completa.is_file()).then_some(completa),
            editores: Consulta::nueva(ctx, || Some(enlaces::editores_instalados())),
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
        self.de_paso = true;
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
            ui.vertical_centered(|ui| ui.label("No hay agentes en marcha."));
            ui.add_space(4.0);
            tema::nota_centrada(
                ui,
                "Abre Claude, Codex, OpenCode u otro en una terminal y aparecerá aquí.",
            );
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
    /// Con un servidor de salto se prueba ese: al otro no se llega desde aquí.
    fn sondear(&mut self, ctx: &egui::Context, perfil: &Perfil, servidor: Option<&Servidor>) {
        if let Some(cuando) = self.sondeado.get(&perfil.nombre)
            && cuando.elapsed() < REPRUEBA
        {
            return;
        }
        let salto = servidor
            .filter(|s| !s.salto.is_empty())
            .map(|s| s.servidor_de_salto().perfil().argumentos);
        let argumentos = salto.as_ref().unwrap_or(&perfil.argumentos);
        let Some((maquina, puerto)) = ssh::destino_de_perfil(argumentos) else {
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
        configuracion: &Configuracion,
    ) -> Option<Salida> {
        let mut salida = None;
        let ctx = ui.ctx().clone();
        let doble = configuracion.abrir_perfiles == AbrirPerfiles::DobleClic;
        ui.vertical_centered(|ui| {
            if let Some(orden) = menu_agregar_conexion(ui) {
                salida = Some(Salida::Servidor(orden, None));
            }
            let gestor = Boton::nuevo(egui_phosphor::regular::KEY, "Gestor de SSH");
            if gestor.mostrar(ui).clicked() {
                salida = Some(Salida::Servidor(servidores::Orden::Gestor, None));
            }
        });
        ui.add_space(4.0);
        tema::nota_centrada(
            ui,
            if doble {
                "Doble clic para abrir, clic derecho para más opciones."
            } else {
                "Clic para abrir, clic derecho para más opciones."
            },
        );
        for nombre in ["Terminales", "Servidores SSH", "Telnet y serie"] {
            let grupo: Vec<&Perfil> = perfiles
                .iter()
                .filter(|p| nombre == nombre_de_grupo(p))
                .collect();
            if grupo.is_empty() {
                continue;
            }
            ui.add_space(8.0);
            tema::nota_centrada(ui, nombre);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (grupo, perfiles) in por_grupo(grupo, configuracion) {
                    if !grupo.is_empty() {
                        let pedido = self.fila_de_grupo(ui, paleta, &grupo, &perfiles);
                        salida = pedido.or(salida.take());
                        if self.grupos_cerrados.contains(&grupo) {
                            continue;
                        }
                    }
                    for perfil in perfiles {
                        let elegida = self.fila_de_perfil(ui, paleta, perfil, configuracion, doble);
                        salida = elegida.or(salida.take());
                    }
                }
            });
        }
        if perfiles.iter().any(Perfil::es_ssh) {
            ctx.request_repaint_after(REPRUEBA);
        }
        salida
    }

    /// Encabezado de un grupo de servidores: un clic lo abre o lo cierra.
    fn fila_de_grupo(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        grupo: &str,
        perfiles: &[&Perfil],
    ) -> Option<Salida> {
        use egui_phosphor::regular as iconos;
        let tam = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        let (_, rect) = ui.allocate_space(tam);
        let id = ui.scope_id().with(("grupo", grupo));
        let resp = ui.interact(rect, id, egui::Sense::click());
        if resp.hovered() || resp.has_focus() || resp.context_menu_opened() {
            ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
        }
        tema::marcar_foco(ui, &resp);
        let cerrado = self.grupos_cerrados.contains(grupo);
        let icono = if cerrado {
            iconos::CARET_RIGHT
        } else {
            iconos::CARET_DOWN
        };
        let y = rect.center().y;
        ui.painter().text(
            egui::pos2(rect.min.x + 14.0, y),
            egui::Align2::CENTER_CENTER,
            icono,
            tema::letra(ui, 12.0),
            paleta.texto_tenue,
        );
        let x = rect.min.x + 30.0;
        let texto = format!("{grupo} ({})", perfiles.len());
        let nombre = recortado(ui, &texto, 12.0, paleta.texto_tenue, rect.max.x - 6.0 - x);
        let donde = egui::pos2(x, y - nombre.size().y / 2.0);
        ui.painter().galley(donde, nombre, paleta.texto_tenue);
        // Intro sobre la fila ya cuenta como un clic.
        if resp.clicked() {
            if cerrado {
                self.grupos_cerrados.remove(grupo);
            } else {
                self.grupos_cerrados.insert(grupo.to_owned());
            }
        }
        let mut salida = None;
        let mut abrir = |en_paneles| {
            salida = Some(Salida::AbrirVarios {
                perfiles: perfiles.iter().map(|p| (*p).clone()).collect(),
                en_paneles,
            });
        };
        botones::menu_de_fila(ui, &resp, 30.0).show(|ui| {
            if ui.button("Abrir todos en pestañas").clicked() {
                abrir(false);
            }
            let caben = (2..=PANELES_POR_GRUPO).contains(&perfiles.len());
            let boton = ui.add_enabled(caben, egui::Button::new("Abrir todos en paneles"));
            if boton
                .on_disabled_hover_text(format!("Para 2 a {PANELES_POR_GRUPO} servidores"))
                .clicked()
            {
                abrir(true);
            }
        });
        salida
    }

    fn fila_de_perfil(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        perfil: &Perfil,
        configuracion: &Configuracion,
        doble: bool,
    ) -> Option<Salida> {
        let mut salida = None;
        // Los de `~/.ssh/config` se editan en su archivo.
        let mut servidores = configuracion.servidores.iter();
        let servidor = servidores.find(|s| s.nombre == perfil.nombre && s.perfil() == *perfil);
        let alcance = perfil.es_ssh().then(|| {
            self.sondear(ui.ctx(), perfil, servidor);
            let estados = self.alcance.lock().ok();
            let estado = estados.and_then(|e| e.get(&perfil.nombre).copied());
            estado.unwrap_or(Alcance::Probando)
        });
        let resp = dibujar_perfil(ui, paleta, perfil, alcance);
        let intro = resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if doble && resp.clicked() && !intro {
            resp.request_focus();
            self.fila_elegida = true;
        }
        if resp.double_clicked() || intro || (!doble && resp.clicked()) {
            salida = Some(Salida::NuevaPestana(perfil.clone()));
        }
        let menu = botones::menu_de_fila(ui, &resp, 30.0).show(|ui| {
            if ui.button("Abrir").clicked() {
                salida = Some(Salida::NuevaPestana(perfil.clone()));
            }
            let local = perfil.conexion == Conexion::Programa && !perfil.es_remoto();
            if local
                && crate::administrador::se_ofrece()
                && ui.button("Abrir como administrador").clicked()
            {
                salida = Some(Salida::ComoAdministrador(perfil.clone()));
            }
            let propio = configuracion.perfiles.iter().any(|p| p == perfil);
            let orden = if perfil.conexion != Conexion::Programa || servidor.is_some() {
                menu_de_servidor(ui, servidor)
            } else if perfil.es_ssh() {
                menu_de_ssh(ui, propio)
            } else {
                let del_equipo = self.es_del_equipo(perfil, configuracion);
                menu_de_terminal(ui, propio && !del_equipo)
            };
            if let Some(orden) = orden {
                salida = Some(Salida::Servidor(orden, Some(perfil.clone())));
            }
        });
        if menu.is_none() && !resp.has_focus() {
            let mut partes = Vec::new();
            if let Some(alcance) = alcance {
                partes.push(match servidor.filter(|s| !s.salto.is_empty()) {
                    Some(s) => format!("{}: {}", s.salto, alcance.texto().to_lowercase()),
                    None => alcance.texto().to_owned(),
                });
            }
            if let Some(s) = servidor {
                partes.push(s.destino.clone());
                if !s.llave.is_empty() {
                    partes.push(format!("Llave {}", nombre_de_llave(&s.llave)));
                }
            }
            partes.push("Clic derecho: más opciones".to_owned());
            resp.on_hover_text(partes.join("\n"));
        }
        salida
    }

    /// Lo detectó Krust y no lo agregó el usuario. Consulta el disco: se recuerda mientras el menú
    /// sea del mismo perfil.
    fn es_del_equipo(&mut self, perfil: &Perfil, configuracion: &Configuracion) -> bool {
        if let Some((nombre, del_equipo)) = &self.menu_de
            && *nombre == perfil.nombre
        {
            return *del_equipo;
        }
        let detectados = configuracion.perfiles_del_equipo();
        let del_equipo = detectados.iter().any(|p| p.nombre == perfil.nombre);
        self.menu_de = Some((perfil.nombre.clone(), del_equipo));
        del_equipo
    }
}

fn icono_de(vista: Vista) -> &'static str {
    use egui_phosphor::regular as iconos;
    match vista {
        Vista::Sesiones => iconos::TREE_STRUCTURE,
        Vista::Agentes => iconos::SPARKLE,
        Vista::Archivos => iconos::FILE_CODE,
        Vista::Git => iconos::GIT_BRANCH,
        Vista::Perfiles => iconos::GLOBE,
    }
}

/// «Agregar conexión», con los tipos que hay.
pub fn menu_agregar_conexion(ui: &mut egui::Ui) -> Option<servidores::Orden> {
    use servidores::Orden;
    let mut elegida = None;
    Boton::nuevo(egui_phosphor::regular::PLUS, "Agregar conexión").menu(ui, |ui| {
        for (texto, orden) in [
            ("Servidor SSH", Orden::Nuevo),
            ("Telnet", Orden::NuevoTelnet),
            ("Puerto serie", Orden::NuevoSerie),
        ] {
            if ui.button(texto).clicked() {
                elegida = Some(orden);
            }
        }
        ui.separator();
        if ui.button("Importar de PuTTY o MobaXterm").clicked() {
            elegida = Some(Orden::Importar);
        }
    });
    elegida
}

/// Fila de un perfil. La de un servidor dice si responde, con una forma y no solo con un color.
fn dibujar_perfil(
    ui: &mut egui::Ui,
    paleta: &Paleta,
    perfil: &Perfil,
    alcance: Option<Alcance>,
) -> egui::Response {
    use egui_phosphor::regular as iconos;
    let tam = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    let (_, rect) = ui.allocate_space(tam);
    // Con el nombre y no con la posición: si la lista cambia, el menú abierto sigue en el suyo.
    let id = ui.scope_id().with(("perfil", &perfil.nombre));
    let resp = ui.interact(rect, id, egui::Sense::click());
    if resp.hovered() || resp.has_focus() || resp.context_menu_opened() {
        ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
    }
    tema::marcar_foco(ui, &resp);
    let y = rect.center().y;
    ui.painter().text(
        egui::pos2(rect.min.x + 14.0, y),
        egui::Align2::CENTER_CENTER,
        super::icono_de(perfil),
        tema::letra(ui, 15.0),
        paleta.texto_tenue,
    );
    let mut derecha = rect.max.x - 6.0;
    if let Some(alcance) = alcance {
        let texto = alcance.texto();
        let (icono, color) = match alcance {
            Alcance::Responde => (iconos::CHECK_CIRCLE, paleta.exito),
            Alcance::NoResponde => (iconos::X_CIRCLE, paleta.peligro),
            Alcance::Probando => (iconos::CIRCLE_DASHED, paleta.texto_tenue),
        };
        let ancho_de = |texto: String, tam| {
            ui.painter()
                .layout_no_wrap(texto, tema::letra(ui, tam), color)
                .size()
                .x
        };
        let completo = format!("{icono} {texto}");
        let ocupa = 38.0 + ancho_de(perfil.nombre.clone(), 13.0) + ancho_de(completo.clone(), 11.0);
        // Antes que cortar el nombre, queda solo el icono: su forma ya dice el estado.
        let cabe = rect.min.x + ocupa <= derecha;
        let zona = ui.painter().text(
            egui::pos2(derecha, y),
            egui::Align2::RIGHT_CENTER,
            if cabe { completo } else { icono.to_owned() },
            tema::letra(ui, 11.0),
            color,
        );
        derecha = zona.min.x - 8.0;
    }
    let x = rect.min.x + 30.0;
    let nombre = recortado(ui, &perfil.nombre, 13.0, paleta.texto, derecha - x);
    let donde = egui::pos2(x, y - nombre.size().y / 2.0);
    ui.painter().galley(donde, nombre, paleta.texto);
    resp
}

/// Los botones de un menú. Devuelve la orden del que se pulsó.
fn opciones_de_menu(
    ui: &mut egui::Ui,
    opciones: &[(&str, servidores::Orden)],
) -> Option<servidores::Orden> {
    let pulsada =
        |(texto, orden): &(&str, servidores::Orden)| ui.button(*texto).clicked().then_some(*orden);
    // Sin parar en la primera: hay que dibujar todas.
    opciones.iter().map(pulsada).fold(None, Option::or)
}

/// Opciones de una conexión guardada. Sin `servidor` es telnet o un puerto serie.
fn menu_de_servidor(ui: &mut egui::Ui, servidor: Option<&Servidor>) -> Option<servidores::Orden> {
    use servidores::Orden;
    let mut opciones = vec![("Editar", Orden::Editar), ("Duplicar", Orden::Duplicar)];
    let mut instalar = String::new();
    if let Some(servidor) = servidor {
        opciones.push(("Probar acceso", Orden::Probar));
        if !servidor.llave.is_empty() {
            instalar = format!("Instalar la llave {}", nombre_de_llave(&servidor.llave));
            opciones.push((&instalar, Orden::Instalar));
            opciones.push(("Cambiar clave de la llave", Orden::Clave));
        }
        opciones.push(("Gestor de SSH", Orden::Gestor));
    }
    let elegida = opciones_de_menu(ui, &opciones);
    drop(instalar);
    ui.separator();
    elegida.or(opciones_de_menu(ui, &[("Quitar", Orden::Quitar)]))
}

/// Opciones de un perfil que abre `ssh` y no es un servidor de Krust: `propio`, del usuario; si no,
/// de `~/.ssh/config`.
fn menu_de_ssh(ui: &mut egui::Ui, propio: bool) -> Option<servidores::Orden> {
    use servidores::Orden;
    if !propio {
        return opciones_de_menu(ui, &[("Abrir ~/.ssh/config", Orden::ConfigSsh)]);
    }
    let elegida = opciones_de_menu(
        ui,
        &[
            ("Convertir en servidor SSH", Orden::Convertir),
            ("Editar en Ajustes", Orden::EnAjustes),
        ],
    );
    ui.separator();
    elegida.or(opciones_de_menu(ui, &[("Quitar", Orden::Quitar)]))
}

/// Opciones de una terminal de este equipo. Las que detectó Krust no se quitan: se ocultan.
fn menu_de_terminal(ui: &mut egui::Ui, propia: bool) -> Option<servidores::Orden> {
    use servidores::Orden;
    let elegida = opciones_de_menu(ui, &[("Editar en Ajustes", Orden::EnAjustes)]);
    ui.separator();
    let quitar = if propia {
        ("Quitar", Orden::Quitar)
    } else {
        ("Ocultar", Orden::Ocultar)
    };
    elegida.or(opciones_de_menu(ui, &[quitar]))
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
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), tema::alto_de_fila(ui)),
        egui::Sense::click(),
    );
    tema::marcar_foco(ui, &resp);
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
            egui::FontId::monospace(12.0 * tema::escala(ui)),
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
                tema::letra(ui, 11.0),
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

fn tarjeta(ui: &mut egui::Ui, paleta: &Paleta, fila: &FilaSesion) -> egui::Response {
    let f = tema::escala(ui);
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 48.0 * f),
        egui::Sense::click(),
    );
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
    tema::marcar_foco(ui, &resp);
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
        tema::letra(ui, 20.0),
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
            egui::pos2(derecha, rect.min.y + 15.0 * f),
            egui::Align2::RIGHT_CENTER,
            arbol_git::hace(fila.inactiva.as_secs()),
            tema::letra(ui, 11.0),
            paleta.texto_tenue,
        );
        derecha = zona.min.x - 6.0;
    }
    if let Some(color) = color {
        pintor.circle_filled(egui::pos2(derecha - 4.0, rect.min.y + 15.0 * f), 4.0, color);
        derecha -= 14.0;
    }
    let titulo = recortado(ui, &fila.titulo, 14.0, paleta.texto, derecha - izquierda);
    pintor.galley(
        egui::pos2(izquierda, rect.min.y + 15.0 * f - titulo.size().y / 2.0),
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
            egui::pos2(x, rect.min.y + 33.0 * f - texto.size().y / 2.0),
            texto,
            color,
        );
        x += ancho + 6.0;
    }
    resp
}

/// Con qué abrir un archivo de este equipo, y qué más hacer con su ruta.
pub fn menu_abrir_con(
    ui: &mut egui::Ui,
    editores: Option<&Vec<Editor>>,
    editor_propio: bool,
    destino: &Destino,
) -> Option<Salida> {
    let Destino::Archivo { ruta, linea, .. } = destino else {
        return None;
    };
    let mut salida = None;
    if editor_propio && ui.button("Editor de Ajustes").clicked() {
        salida = Some(Salida::AbrirFuera(destino.clone()));
    }
    for editor in editores.into_iter().flatten() {
        if ui.button(editor.nombre).clicked() {
            salida = Some(Salida::AbrirEn(editor.clone(), ruta.clone(), *linea));
        }
    }
    if !editor_propio && ui.button("Programa del sistema").clicked() {
        salida = Some(Salida::AbrirFuera(destino.clone()));
    }
    ui.separator();
    if ui.button("Mostrar en su carpeta").clicked() {
        salida = Some(Salida::MostrarEnCarpeta(ruta.clone()));
    }
    if ui.button("Copiar ruta").clicked() {
        salida = Some(Salida::Copiar(ruta.to_string_lossy().into_owned()));
    }
    salida
}

/// Opciones de la ventana de diferencias. `editor_propio`: hay un editor elegido en Ajustes.
fn franja_de_diferencia(
    ui: &mut egui::Ui,
    diferencia: &mut Diferencia,
    ajustar: &mut bool,
    editor_propio: bool,
) -> Option<Salida> {
    use egui_phosphor::regular as iconos;
    let mut salida = None;
    ui.horizontal(|ui| {
        let boton = Boton::nuevo(iconos::ARROW_ELBOW_DOWN_LEFT, "Ajustar líneas")
            .ayuda("El texto largo sigue en la línea siguiente (Alt+Z)")
            .marcado(*ajustar);
        *ajustar ^= boton.mostrar(ui).clicked();
        let lineas = diferencia.lineas.revisar().and_then(Option::as_ref);
        if let Some(lineas) = lineas.filter(|l| !l.is_empty()) {
            let copiar = Boton::nuevo(iconos::COPY, "Copiar")
                .ayuda("Copiar las diferencias")
                .mostrar(ui);
            if copiar.clicked() {
                salida = Some(Salida::Copiar(lineas.join("\n")));
            }
        }
        // Un archivo borrado no se puede abrir.
        let Some(ruta) = diferencia.ruta.clone() else {
            return;
        };
        let linea = lineas.and_then(|l| primera_cambiada(l));
        let destino = Destino::Archivo {
            ruta: ruta.clone(),
            linea,
            columna: None,
        };
        let editores = diferencia.editores.revisar().and_then(Option::as_ref);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            Boton::nuevo(iconos::ARROW_SQUARE_OUT, "Abrir con").menu(ui, |ui| {
                // Sin pisar lo que ya se eligió en este cuadro.
                if let Some(elegida) = menu_abrir_con(ui, editores, editor_propio, &destino) {
                    salida = Some(elegida);
                }
            });
            if Boton::nuevo(iconos::EYE, "Ver archivo")
                .ayuda("Abrirlo en Krust")
                .mostrar(ui)
                .clicked()
            {
                salida = Some(Salida::Abrir(destino.clone()));
            }
        });
    });
    salida
}

/// Línea del archivo actual donde empieza el primer cambio.
fn primera_cambiada(lineas: &[String]) -> Option<u32> {
    let inicio = lineas.iter().position(|l| l.starts_with("@@"))?;
    let (_, nuevo) = lineas[inicio].split_once('+')?;
    let numero: u32 = nuevo.split([',', ' ']).next()?.parse().ok()?;
    let iguales = lineas[inicio + 1..]
        .iter()
        .take_while(|l| !l.starts_with(['+', '-', '@']))
        .count();
    Some((numero + iguales as u32).max(1))
}

/// Corta cada línea en trozos de `columnas` celdas (un ideograma o un emoji ocupa dos), con el
/// primer byte de la línea entera: dice de qué tipo es.
fn partir_lineas(lineas: &[String], columnas: usize) -> Vec<(u8, &str)> {
    let mut filas = Vec::new();
    for linea in lineas {
        let tipo = linea.as_bytes().first().copied().unwrap_or(b' ');
        let (mut inicio, mut ocupado) = (0, 0);
        for (i, letra) in linea.char_indices() {
            let ancho = letra.width().unwrap_or(0);
            if ocupado + ancho > columnas && i > inicio {
                filas.push((tipo, &linea[inicio..i]));
                (inicio, ocupado) = (i, 0);
            }
            ocupado += ancho;
        }
        filas.push((tipo, &linea[inicio..]));
    }
    filas
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_editor_se_abre_en_el_primer_cambio() {
        let en = |texto: &str| {
            let lineas: Vec<String> = texto.lines().map(str::to_owned).collect();
            primera_cambiada(&lineas)
        };
        assert_eq!(
            en("@@ -186,3 +186,6 @@ fn a() {\n uno\n dos\n+tres"),
            Some(188)
        );
        assert_eq!(en("@@ -0,0 +1 @@\n+uno"), Some(1));
        assert_eq!(en("@@ -1,2 +0,0 @@\n-uno"), Some(1));
        assert_eq!(en("Binary files a and b differ"), None);
    }

    #[test]
    fn una_linea_larga_sigue_en_la_siguiente_con_su_tipo() {
        let lineas = ["+añadida".to_owned(), String::new(), "-ab".to_owned()];
        let esperado = [(b'+', "+aña"), (b'+', "dida"), (b' ', ""), (b'-', "-ab")];
        assert_eq!(partir_lineas(&lineas, 4), esperado);
        assert_eq!(partir_lineas(&lineas, usize::MAX).len(), 3);
        let anchas = [" 漢字漢".to_owned()];
        assert_eq!(partir_lineas(&anchas, 4), [(b' ', " 漢"), (b' ', "字漢")]);
    }
}
