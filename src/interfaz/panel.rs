//! Un panel: un shell con su grilla, su emulador y su estado de vista.

use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use super::agentes::{self, Agente, Cuenta};
use super::atajos;
use super::busqueda::Busqueda;
use super::enlaces;
use super::entrada;
use super::envio::{self, Envio};
use super::pegado;
use super::salida;
use super::vista_terminal::EstadoVista;
use crate::configuracion::envio::Destino;
use crate::configuracion::{Conexion, Configuracion, Perfil};
use crate::pty::{Acceso, EventoPty, Integracion, Prisa, SesionPty};
use crate::riesgos;
use crate::terminal::grilla::Grilla;
use crate::terminal::parser::{Emulador, Rgb};

const COLUMNAS_INICIALES: usize = 120;
const FILAS_INICIALES: usize = 32;

/// Cuánto puede esperar el cuadro que lea la salida nueva. Con salida masiva se dibuja a unos 30
/// cuadros por segundo, no a cada trozo; si el panel no se ve, basta con mantener al día su estado.
fn espera_para_redibujar(prisa: Prisa, a_la_vista: bool) -> Duration {
    match (prisa, a_la_vista) {
        // Con una espera de cero, egui dibuja dos cuadros en vez de uno.
        (Prisa::Urgente, _) | (Prisa::Normal, true) => Duration::from_millis(1),
        (Prisa::Rafaga, true) => Duration::from_millis(33),
        (Prisa::Normal | Prisa::Rafaga, false) => Duration::from_millis(250),
    }
}

fn pedir_redibujo(contexto: &egui::Context, lugar: &LugarActual, prisa: Prisa) {
    let lugar = *lugar.lock().unwrap_or_else(PoisonError::into_inner);
    let espera = espera_para_redibujar(prisa, lugar.a_la_vista);
    contexto.request_repaint_after_for(espera, lugar.ventana);
}

/// Dónde está un panel.
#[derive(Clone, Copy)]
struct Lugar {
    ventana: egui::ViewportId,
    /// Está en la pestaña activa de su ventana.
    a_la_vista: bool,
}

/// La consulta también el hilo que lee del shell.
type LugarActual = Arc<Mutex<Lugar>>;

fn lugar_inicial(contexto: &egui::Context) -> LugarActual {
    Arc::new(Mutex::new(Lugar {
        ventana: contexto.viewport_id(),
        a_la_vista: true,
    }))
}

fn integracion_de(configuracion: &Configuracion) -> Integracion {
    Integracion {
        avisar: configuracion.integracion_shell,
        starship: configuracion.usar_starship,
        prompt_propio: configuracion.usar_starship && configuracion.prompt.activo,
        avisa_de_agentes: configuracion.avisos,
    }
}

fn abrir_sesion(
    perfil: &Perfil,
    carpeta: &str,
    integracion: Integracion,
    (columnas, filas): (usize, usize),
    al_recibir: impl Fn(Prisa) + Send + Sync + 'static,
) -> Result<SesionPty, String> {
    let (columnas, filas) = (columnas as u16, filas as u16);
    match perfil.conexion {
        Conexion::Programa => SesionPty::iniciar(
            &perfil.programa,
            &perfil.argumentos,
            carpeta,
            integracion,
            columnas,
            filas,
            al_recibir,
        ),
        Conexion::Telnet => SesionPty::telnet(
            &perfil.destino,
            perfil.puerto_telnet(),
            Acceso::nuevo(
                &perfil.usuario,
                crate::clave::leer(&perfil.nombre_de_clave()),
            ),
            columnas,
            filas,
            al_recibir,
        ),
        Conexion::Serie => SesionPty::serie(&perfil.destino, perfil.baudios(), al_recibir),
    }
}

/// La carpeta existe y está en este equipo o en una unidad asignada.
pub fn es_carpeta_local(ruta: &str) -> bool {
    let carpeta = Path::new(ruta);
    !ruta.trim().is_empty() && !enlaces::es_de_red(carpeta) && carpeta.is_dir()
}

pub struct PegadoEnDuda {
    pub texto: String,
    pub hallazgos: Vec<riesgos::Hallazgo>,
    /// El shell ejecutará cada línea en cuanto la reciba.
    pub se_ejecuta: bool,
}

/// Una terminal abierta, en la ventana que sea.
struct Abierta {
    perfil: Mutex<Perfil>,
    cerrar: AtomicBool,
}

impl Abierta {
    fn es_de(&self, perfil: &Perfil) -> bool {
        let suyo = self.perfil.lock().unwrap_or_else(PoisonError::into_inner);
        perfil.abre_lo_mismo(&suyo)
    }
}

/// Las de todas las ventanas. Una que ya se cerró queda vacía hasta que se abre otra.
static ABIERTAS: Mutex<Vec<Weak<Abierta>>> = Mutex::new(Vec::new());

fn anotar_abierta(perfil: &Perfil) -> Arc<Abierta> {
    let abierta = Arc::new(Abierta {
        perfil: Mutex::new(perfil.clone()),
        cerrar: AtomicBool::new(false),
    });
    let mut abiertas = ABIERTAS.lock().unwrap_or_else(PoisonError::into_inner);
    abiertas.retain(|a| a.strong_count() > 0);
    abiertas.push(Arc::downgrade(&abierta));
    abierta
}

fn abiertas_de(perfil: &Perfil) -> Vec<Arc<Abierta>> {
    let abiertas = ABIERTAS.lock().unwrap_or_else(PoisonError::into_inner);
    let vivas = abiertas.iter().filter_map(Weak::upgrade);
    vivas.filter(|a| a.es_de(perfil)).collect()
}

/// Terminales abiertas con ese perfil, en todas las ventanas.
pub fn sesiones_de(perfil: &Perfil) -> usize {
    abiertas_de(perfil).len()
}

/// Pide a todas las ventanas que cierren las suyas.
pub fn pedir_cierre_de(perfil: &Perfil) {
    for abierta in abiertas_de(perfil) {
        abierta.cerrar.store(true, Ordering::Relaxed);
    }
}

/// Lo que recibió el panel con foco, para repetirlo en los demás de su pestaña.
pub struct Replica {
    /// Con una selección, Ctrl+C copia en vez de interrumpir.
    hay_seleccion: bool,
    /// Lo pegado, ya revisado.
    textos: Vec<String>,
}

pub struct Panel {
    /// Se toma en cada cuadro.
    pub replica: Option<Replica>,
    pub grilla: Grilla,
    emulador: Emulador,
    sesion: Option<SesionPty>,
    /// Error al lanzar el shell, para mostrarlo en la barra de estado.
    pub aviso: Option<String>,
    pub vista: EstadoVista,
    /// Perfil con el que se abrió; los paneles nuevos de la misma pestaña lo heredan.
    pub perfil: Perfil,
    /// Carpeta en la que se abrió; vacía, la personal.
    carpeta_inicial: String,
    /// Aviso pendiente de ver (solo se llena si el panel no está a la vista).
    pub aviso_actividad: Actividad,
    /// Barra de búsqueda abierta en este panel.
    pub busqueda: Option<Busqueda>,
    ultima_salida: Instant,
    /// Cuándo empezó a escribir después del último silencio.
    inicio_de_trabajo: Instant,
    /// Agente de IA que corre en el shell.
    pub agente: Option<Agente>,
    /// Agente que acaba de salir: su última tanda de salida todavía no se avisó.
    agente_anterior: Option<&'static str>,
    /// Último aviso que pidió un programa del panel.
    ultimo_mensaje: Option<(Instant, String)>,
    campana_avisada: bool,
    contexto: egui::Context,
    lugar: LugarActual,
    integracion: Integracion,
    /// La conexión se cayó o el programa falló al abrirse: Intro vuelve a lanzarlo.
    esperando_reconexion: bool,
    como_cerrar: String,
    /// Cuándo se lanzó el programa y si el usuario ya le escribió algo.
    iniciada: Instant,
    hubo_entrada: bool,
    /// Comando de un proyecto, que se escribe cuando el shell muestra su prompt.
    comando_inicial: Option<String>,
    /// Texto pegado que parece peligroso: espera a que el usuario decida.
    pub pegado_en_duda: Option<PegadoEnDuda>,
    /// Archivos que van al servidor de esta terminal, aceptados o no.
    pub envio: Option<Envio>,
    /// Último servidor que se encontró en la terminal, y cuándo.
    servidor_visto: Option<(Instant, Option<Destino>)>,
    /// Tamaño que tendrá la terminal cuando deje de cambiar, y desde cuándo se pide.
    tamano_pendiente: Option<((usize, usize), Instant)>,
    /// Ya recibió su primer tamaño real.
    medido: bool,
    abierta: Arc<Abierta>,
    /// Archivo en el que se guarda lo que sale.
    salida: Option<salida::Archivo>,
}

impl Drop for Panel {
    /// Lo que quedaba en la pantalla también va al archivo.
    fn drop(&mut self) {
        let _ = self.dejar_de_guardar();
    }
}

/// Tiempo en el que un programa que termina con error se considera que falló al abrirse.
const ARRANQUE: Duration = Duration::from_secs(10);

/// Lo que se espera, como mucho, el contenido que sigue a un borrado de pantalla.
const ESPERA_TRAS_BORRAR: Duration = Duration::from_millis(8);

/// Tiempo que un tamaño nuevo debe mantenerse antes de avisar al programa. Con el botón del ratón
/// pulsado se espera más: quien arrastra un borde suele detenerse un momento sin haber terminado.
const TAMANO_ESTABLE: Duration = Duration::from_millis(80);
const TAMANO_ESTABLE_ARRASTRANDO: Duration = Duration::from_millis(400);

/// Lo que pasó en un panel mientras no se miraba.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
pub enum Actividad {
    #[default]
    Ninguna,
    /// Está escribiendo salida ahora mismo.
    Trabajando,
    /// Escribió y se quedó en silencio: terminó o espera respuesta.
    Lista,
    /// El programa envió BEL.
    Campana,
}

/// Segundos de silencio tras los que una salida se considera terminada.
const SILENCIO: Duration = Duration::from_secs(3);

/// Lo que debe durar la salida de un agente para contar como trabajo: menos es que se redibujó, por
/// ejemplo al perder el foco.
const TRABAJO_MINIMO: Duration = Duration::from_millis(1500);

/// Tiempo mínimo entre dos avisos pedidos por los programas de un panel, y entre dos iguales.
const ENTRE_MENSAJES: Duration = Duration::from_secs(5);
const ENTRE_MENSAJES_IGUALES: Duration = Duration::from_secs(60);

/// Orden que lleva a esa carpeta. `None` si el shell no se conoce o la entendería mal.
fn orden_para_ir_a(programa: &str, carpeta: &str) -> Option<String> {
    let simple = entrada::nombre_de_shell(programa);
    match simple.as_str() {
        "pwsh" | "powershell" => {
            // PowerShell también cierra con las comillas tipográficas; dobles, valen por una.
            let mut dentro = String::with_capacity(carpeta.len() + 2);
            for c in carpeta.chars() {
                dentro.push(c);
                if "'\u{2018}\u{2019}\u{201a}\u{201b}".contains(c) {
                    dentro.push(c);
                }
            }
            Some(format!("Set-Location -LiteralPath '{dentro}'"))
        }
        // Aun entre comillas, cmd cambia `%NOMBRE%` por su valor.
        "cmd" if !carpeta.contains('%') => Some(format!("cd /d \"{carpeta}\"")),
        _ => None,
    }
    .filter(|_| !carpeta.chars().any(char::is_control))
}

/// «Ctrl+Mayús+W para cerrar», con el atajo vigente; nada si se quitó.
fn como_cerrar(configuracion: &Configuracion) -> String {
    match atajos::atajo_de(&configuracion.atajos, atajos::Orden::CerrarPanel) {
        atajo if atajo.is_empty() => String::new(),
        atajo => format!(", {atajo} para cerrar"),
    }
}

impl Panel {
    /// Los atajos cambiaron en Ajustes.
    pub fn actualizar_atajos(&mut self, configuracion: &Configuracion) {
        self.como_cerrar = como_cerrar(configuracion);
    }

    /// Se quitó su perfil y se eligió cerrar también sus sesiones.
    pub fn debe_cerrarse(&self) -> bool {
        self.abierta.cerrar.load(Ordering::Relaxed)
    }

    /// Al contar o cerrar las sesiones de un perfil, esta es de `perfil` y no del que la abrió.
    pub fn contar_como(&self, perfil: Perfil) {
        *self
            .abierta
            .perfil
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = perfil;
    }

    /// Si se le puede pedir al shell que cambie de carpeta, o por qué no. Solo con el prompt vacío:
    /// a un programa en marcha el texto le llegaría como si lo hubiera escrito el usuario.
    pub fn puede_ir_a_otra_carpeta(&self) -> Result<(), &'static str> {
        let shell = entrada::nombre_de_shell(&self.perfil.programa);
        if self.sesion.is_none() {
            Err("Esta terminal no está en marcha.")
        } else if self.perfil.es_remoto() {
            Err("Esta terminal es de otro equipo.")
        } else if self.agente.is_some() {
            Err("Hay un agente en marcha: lo recibiría como un mensaje.")
        } else if !matches!(shell.as_str(), "pwsh" | "powershell" | "cmd") {
            Err("Solo con PowerShell y cmd.")
        } else if !self.grilla.prompt_vacio() || !self.grilla.nada_tras_el_cursor() {
            Err("La terminal está ocupada o hay algo escrito.")
        } else {
            Ok(())
        }
    }

    /// Lleva el shell a esa carpeta.
    pub fn ir_a_carpeta(&mut self, carpeta: &str) -> Result<(), &'static str> {
        self.puede_ir_a_otra_carpeta()?;
        let orden = orden_para_ir_a(&self.perfil.programa, carpeta)
            .ok_or("El nombre de esa carpeta no se puede escribir en esta terminal.")?;
        self.escribir(format!("{orden}\r").as_bytes());
        Ok(())
    }

    /// Con `carpeta` se abre ahí en vez de en la carpeta del perfil.
    pub fn nuevo(
        contexto: &egui::Context,
        configuracion: &Configuracion,
        perfil: Perfil,
        carpeta: Option<String>,
    ) -> Self {
        let carpeta_inicial = carpeta.unwrap_or_else(|| perfil.directorio.clone());
        let para_redibujar = contexto.clone();
        let lugar = lugar_inicial(contexto);
        let donde = Arc::clone(&lugar);
        let resultado = abrir_sesion(
            &perfil,
            &carpeta_inicial,
            integracion_de(configuracion),
            (COLUMNAS_INICIALES, FILAS_INICIALES),
            move |prisa| pedir_redibujo(&para_redibujar, &donde, prisa),
        );
        let (sesion, aviso) = match resultado {
            Ok(sesion) => (Some(sesion), None),
            Err(error) => (None, Some(error)),
        };
        let mut panel = Self::con_sesion(
            contexto,
            configuracion,
            perfil,
            carpeta_inicial,
            sesion,
            aviso,
        );
        panel.lugar = lugar;
        panel
    }

    /// El panel se ve desde ahora en otra ventana.
    pub fn pasar_a(&mut self, ventana: egui::ViewportId) {
        self.lugar().ventana = ventana;
    }

    /// Si el panel se ve en su ventana: de eso depende cuánto se redibuja por su salida.
    pub fn poner_a_la_vista(&self, a_la_vista: bool) {
        self.lugar().a_la_vista = a_la_vista;
    }

    fn lugar(&self) -> MutexGuard<'_, Lugar> {
        self.lugar.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn con_sesion(
        contexto: &egui::Context,
        configuracion: &Configuracion,
        perfil: Perfil,
        carpeta_inicial: String,
        sesion: Option<SesionPty>,
        aviso: Option<String>,
    ) -> Self {
        Self {
            abierta: anotar_abierta(&perfil),
            grilla: Grilla::con_limite(
                COLUMNAS_INICIALES,
                FILAS_INICIALES,
                configuracion.lineas_historial,
            ),
            emulador: Emulador::nuevo(),
            sesion,
            aviso,
            vista: EstadoVista::default(),
            perfil,
            carpeta_inicial,
            aviso_actividad: Actividad::Ninguna,
            busqueda: None,
            ultima_salida: Instant::now(),
            inicio_de_trabajo: Instant::now(),
            agente: None,
            agente_anterior: None,
            ultimo_mensaje: None,
            campana_avisada: false,
            contexto: contexto.clone(),
            lugar: lugar_inicial(contexto),
            integracion: integracion_de(configuracion),
            esperando_reconexion: false,
            como_cerrar: como_cerrar(configuracion),
            iniciada: Instant::now(),
            hubo_entrada: false,
            comando_inicial: None,
            pegado_en_duda: None,
            envio: None,
            servidor_visto: None,
            replica: None,
            tamano_pendiente: None,
            medido: false,
            salida: None,
        }
    }

    /// Panel de una conexión recuperada (SSH, telnet o serie): no se conecta hasta que el usuario pulse Intro.
    pub fn en_espera(
        contexto: &egui::Context,
        configuracion: &Configuracion,
        perfil: Perfil,
    ) -> Self {
        let carpeta = perfil.directorio.clone();
        let mut panel = Self::con_sesion(contexto, configuracion, perfil, carpeta, None, None);
        let mensaje = format!(
            "\x1b[33m{}: sesión de la vez anterior. Intro para conectar{}.\x1b[0m\r\n",
            panel.perfil.nombre, panel.como_cerrar
        );
        panel
            .emulador
            .procesar(&mut panel.grilla, mensaje.as_bytes());
        panel.esperando_reconexion = true;
        panel
    }

    /// Vuelca en la grilla lo que el shell ha escrito desde el cuadro anterior.
    /// Devuelve `true` si el shell terminó. Pasado `limite` deja el resto para el cuadro
    /// siguiente, para que una salida continua no congele la ventana.
    pub fn leer_salida(&mut self, limite: Instant) -> bool {
        let termino = self.leer_eventos(limite);
        if let Some(archivo) = &mut self.salida {
            let texto = self.grilla.tomar_grabado();
            if !texto.is_empty()
                && let Err(error) = archivo.escribir(&texto)
            {
                self.salida = None;
                self.grilla.terminar_de_grabar();
                self.aviso = Some(error);
            }
        }
        termino
    }

    /// Guarda en un archivo lo que salga desde ahora. Devuelve cuál.
    pub fn guardar_salida(&mut self, carpeta: &str, titulo: &str) -> Result<PathBuf, String> {
        let archivo = salida::Archivo::nuevo(carpeta, titulo)?;
        let ruta = archivo.ruta.clone();
        self.grilla.empezar_a_grabar();
        self.salida = Some(archivo);
        Ok(ruta)
    }

    pub fn archivo_de_salida(&self) -> Option<&Path> {
        self.salida.as_ref().map(|a| a.ruta.as_path())
    }

    /// Termina el archivo con lo que hay en la pantalla.
    pub fn dejar_de_guardar(&mut self) -> Result<Option<PathBuf>, String> {
        let Some(mut archivo) = self.salida.take() else {
            return Ok(None);
        };
        archivo.escribir(&self.grilla.terminar_de_grabar())?;
        Ok(Some(archivo.ruta))
    }

    fn leer_eventos(&mut self, limite: Instant) -> bool {
        let Some(sesion) = &mut self.sesion else {
            return false;
        };
        // Sin salida nueva no se espera: la pantalla puede llevar un rato vacía a propósito.
        let mut espera = Duration::ZERO;
        loop {
            let evento = match sesion.receptor.try_recv() {
                Ok(evento) => evento,
                // Claude Code y otros borran la pantalla y la reescriben en dos envíos: dibujar
                // entre ambos se ve como un parpadeo.
                Err(_) if self.emulador.recien_borrada() && !espera.is_zero() => {
                    match sesion.receptor.recv_timeout(std::mem::take(&mut espera)) {
                        Ok(evento) => evento,
                        Err(_) => break,
                    }
                }
                Err(_) => break,
            };
            match evento {
                EventoPty::Datos(bytes) => {
                    espera = ESPERA_TRAS_BORRAR;
                    let ahora = Instant::now();
                    if ahora.duration_since(self.ultima_salida) >= SILENCIO {
                        self.inicio_de_trabajo = ahora;
                    }
                    self.ultima_salida = ahora;
                    if self.aviso_actividad != Actividad::Campana {
                        self.aviso_actividad = Actividad::Trabajando;
                    }
                    self.emulador.procesar(&mut self.grilla, &bytes);
                    let respuestas = self.emulador.tomar_respuestas();
                    if !respuestas.is_empty() {
                        sesion.escribir(&respuestas);
                    }
                    if std::mem::take(&mut self.grilla.campana) {
                        self.aviso_actividad = Actividad::Campana;
                        self.campana_avisada = false;
                    }
                    if Instant::now() >= limite {
                        self.contexto.request_repaint();
                        return false;
                    }
                }
                EventoPty::Terminado(codigo) => {
                    self.sesion = None;
                    self.agente = None;
                    // Un programa que falla nada más abrirse: si se cerrara el panel, el error no
                    // se llegaría a leer (y con un solo panel se cerraría la ventana).
                    let fallo_al_abrir = codigo.is_some_and(|c| c != 0)
                        && !self.hubo_entrada
                        && self.iniciada.elapsed() < ARRANQUE;
                    if fallo_al_abrir || (self.perfil.es_remoto() && codigo != Some(0)) {
                        let texto = match codigo {
                            Some(c) => format!(" (código {c})"),
                            None => String::new(),
                        };
                        let (que, accion) = if self.perfil.es_remoto() {
                            ("Conexión cerrada", "reconectar")
                        } else {
                            ("El programa del perfil terminó con un error", "reintentar")
                        };
                        // Lo que el programa dejó a medias (pantalla alterna, ratón, una secuencia
                        // cortada) no debe afectar al siguiente.
                        self.grilla.restablecer_modos();
                        let colores = self.emulador.colores_tema;
                        self.emulador = Emulador::nuevo();
                        self.emulador.colores_tema = colores;
                        let mensaje = format!(
                            "\r\n\x1b[33m{que}{texto}. Intro para {accion}{}.\x1b[0m\r\n",
                            self.como_cerrar
                        );
                        self.emulador.procesar(&mut self.grilla, mensaje.as_bytes());
                        self.esperando_reconexion = true;
                        return false;
                    }
                    return true;
                }
            }
        }
        false
    }

    /// Ejecuta `comando` en cuanto el shell esté listo, salvo que el usuario escriba antes.
    pub fn empezar_con(&mut self, comando: &str) {
        let comando: String = comando.chars().filter(|c| !c.is_control()).collect();
        self.comando_inicial = Some(comando).filter(|c| !c.is_empty());
    }

    #[cfg(test)]
    pub fn tiene_comando_inicial(&self) -> bool {
        self.comando_inicial.is_some()
    }

    /// Escribe el comando inicial si ya toca. Un shell que no anuncia su prompt se da por listo
    /// cuando se detiene en algo que lo parece: el arranque puede estar pidiendo una contraseña.
    pub fn revisar_comando_inicial(&mut self, ctx: &egui::Context) {
        const ARRANQUE_MINIMO: Duration = Duration::from_secs(2);
        const CALMA: Duration = Duration::from_millis(700);
        const PACIENCIA: Duration = Duration::from_secs(30);
        if self.comando_inicial.is_none() {
            return;
        }
        let vencio = self.iniciada.elapsed() > PACIENCIA;
        if self.sesion.is_none() || self.hubo_entrada || vencio {
            self.comando_inicial = None;
            return;
        }
        let con_prompt = self
            .grilla
            .marcas
            .last()
            .is_some_and(|m| m.comando.is_some());
        let en_calma = self.iniciada.elapsed() > ARRANQUE_MINIMO
            && self.ultima_salida.elapsed() > CALMA
            && self.grilla.parece_prompt();
        if !(con_prompt || en_calma) {
            ctx.request_repaint_after(Duration::from_millis(200));
            return;
        }
        if let Some(comando) = self.comando_inicial.take() {
            self.escribir(format!("{comando}\r").as_bytes());
        }
    }

    /// Actualiza el aviso según si el panel se está viendo. Devuelve `true` si cambió a «lista»
    /// o «campana» en este cuadro (para avisar a la ventana); `pendiente` recibe cuánto falta
    /// para el siguiente cambio, si lo hay.
    pub fn actualizar_aviso(&mut self, visto: bool, pendiente: &mut Option<Duration>) -> bool {
        if visto {
            self.aviso_actividad = Actividad::Ninguna;
            self.agente_anterior = None;
            // Lo que se vio no cuenta: solo interesa el trabajo hecho sin que se mirara.
            self.inicio_de_trabajo = Instant::now();
            return false;
        }
        match self.aviso_actividad {
            Actividad::Campana => !std::mem::replace(&mut self.campana_avisada, true),
            Actividad::Trabajando => {
                let silencio = self.ultima_salida.elapsed();
                if silencio >= SILENCIO {
                    let trabajo = self.ultima_salida.duration_since(self.inicio_de_trabajo);
                    if self.nombre_de_agente().is_some() && trabajo < TRABAJO_MINIMO {
                        self.aviso_actividad = Actividad::Ninguna;
                        return false;
                    }
                    self.aviso_actividad = Actividad::Lista;
                    true
                } else {
                    let falta = SILENCIO - silencio;
                    *pendiente = Some(pendiente.map_or(falta, |p| p.min(falta)));
                    false
                }
            }
            _ => false,
        }
    }

    /// Hay algo que perder al cerrarlo: un programa a pantalla completa (vim, less), una
    /// conexión SSH o salida escribiéndose ahora mismo. Un shell quieto en su prompt no cuenta.
    pub fn ocupado(&self) -> bool {
        self.sesion.is_some()
            && (self.grilla.en_alterna()
                || self.perfil.es_remoto()
                || (self.ultima_salida.elapsed() < Duration::from_secs(3)
                    && !self.grilla.prompt_vacio()))
    }

    /// Identificador del proceso del shell, si sigue vivo.
    pub fn pid(&self) -> Option<u32> {
        self.sesion.as_ref().and_then(|s| s.pid())
    }

    /// Carpeta en la que está el shell, o en la que se abrió si no la anuncia. `None` si no se
    /// conoce o no sirve para abrir otro panel: en una conexión la ruta es del servidor. Sin otra,
    /// los shells empiezan en la personal.
    pub fn carpeta(&self) -> Option<String> {
        if self.perfil.es_remoto() {
            return None;
        }
        [&self.grilla.directorio, &self.carpeta_inicial]
            .into_iter()
            .find(|c| es_carpeta_local(c))
            .cloned()
            .or_else(|| Some(std::env::home_dir()?.to_string_lossy().into_owned()))
    }

    /// Tiempo sin que salga nada.
    pub fn inactiva(&self) -> Duration {
        self.ultima_salida.elapsed()
    }

    /// Salió texto en los últimos segundos.
    pub fn escribiendo(&self) -> bool {
        self.sesion.is_some() && self.ultima_salida.elapsed() < SILENCIO
    }

    /// Texto en minúsculas de las filas de la pantalla en vivo indicadas.
    fn texto_de_filas(&self, filas: std::ops::Range<usize>) -> String {
        let base = self.grilla.lineas_historial();
        filas
            .filter_map(|f| self.grilla.linea_en_caracteres(base + f))
            .map(|l| l.into_iter().filter(|c| *c != '\0').collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
            .to_lowercase()
    }

    /// Actualiza qué agente corre aquí según los `programas` que cuelgan del shell. Devuelve `true`
    /// si acaba de empezar uno.
    pub fn reconocer_agente(&mut self, programas: &[String]) -> bool {
        let actual = self.agente.as_ref().map(|a| a.nombre);
        let nombre = self.sesion.as_ref().and_then(|_| {
            agentes::reconocer(
                programas,
                actual,
                self.perfil.es_ssh(),
                &self.grilla.titulo,
                || self.texto_de_filas(0..self.grilla.filas),
            )
        });
        if actual == nombre {
            return false;
        }
        self.agente_anterior = actual.filter(|_| self.aviso_actividad == Actividad::Trabajando);
        self.agente = nombre.map(|nombre| Agente {
            nombre,
            desde: Instant::now(),
            cuenta: Cuenta::Inicio,
            base: None,
        });
        if self.agente.is_some() {
            // Lo que salió antes es del arranque del shell, no trabajo suyo.
            self.inicio_de_trabajo = Instant::now();
        }
        self.agente.is_some()
    }

    /// El agente que corre aquí, o el que acaba de salir y aún no se avisó.
    fn nombre_de_agente(&self) -> Option<&'static str> {
        let actual = self.agente.as_ref().map(|a| a.nombre);
        actual.or(self.agente_anterior)
    }

    /// Agente al que se debe la señal que acaba de dar `actualizar_aviso`.
    pub fn agente_a_avisar(&mut self) -> Option<&'static str> {
        let nombre = self.nombre_de_agente();
        self.agente_anterior = None;
        nombre
    }

    /// Aviso que pidió un programa (OSC 9 y 777), salvo que esté repitiéndolos sin parar. Si el
    /// panel está a la vista se descarta, y no cuenta como repetido la próxima vez.
    pub fn tomar_mensaje(&mut self, a_la_vista: bool) -> Option<String> {
        let mensaje = self.grilla.mensaje.take()?;
        if a_la_vista {
            return None;
        }
        if let Some((cuando, ultimo)) = &self.ultimo_mensaje {
            let espera = if *ultimo == mensaje {
                ENTRE_MENSAJES_IGUALES
            } else {
                ENTRE_MENSAJES
            };
            if cuando.elapsed() < espera {
                return None;
            }
        }
        self.ultimo_mensaje = Some((Instant::now(), mensaje.clone()));
        Some(mensaje)
    }

    /// Un agente muestra una pregunta de permiso en las últimas filas de la pantalla.
    pub fn pide_permiso(&self) -> bool {
        const PISTAS: [&str; 5] = [
            "do you want to",
            "would you like to",
            "esc to cancel",
            "(y/n)",
            "[y/n]",
        ];
        let filas = self.grilla.filas;
        let texto = self.texto_de_filas(filas.saturating_sub(15)..filas);
        PISTAS.iter().any(|p| texto.contains(p))
    }

    /// Lanza de nuevo el programa del perfil en este mismo panel.
    fn reconectar(&mut self) {
        let contexto = self.contexto.clone();
        let lugar = Arc::clone(&self.lugar);
        let resultado = abrir_sesion(
            &self.perfil,
            &self.carpeta_inicial,
            self.integracion,
            (self.grilla.columnas, self.grilla.filas),
            move |prisa| pedir_redibujo(&contexto, &lugar, prisa),
        );
        self.esperando_reconexion = false;
        match resultado {
            Ok(sesion) => {
                self.grilla.limpiar_seleccion();
                self.sesion = Some(sesion);
                self.aviso = None;
                self.iniciada = Instant::now();
                self.hubo_entrada = false;
            }
            Err(error) => {
                self.aviso = Some(error);
                self.esperando_reconexion = true;
            }
        }
    }

    /// Colores del tema para contestar a las consultas del programa (OSC 10 y 11).
    pub fn fijar_colores(&mut self, texto: Rgb, fondo: Rgb) {
        self.emulador.colores_tema = (texto, fondo);
    }

    /// Avisa al programa de que la ventana (o este panel) ganó o perdió el foco, si lo pidió.
    pub fn avisar_foco(&mut self, con_foco: bool) {
        if !self.grilla.reportar_foco {
            return;
        }
        if let Some(sesion) = &mut self.sesion {
            sesion.escribir(if con_foco { b"\x1b[I" } else { b"\x1b[O" });
        }
    }

    /// Cambia el tamaño cuando deja de variar. Al arrastrar un borde pasa por decenas de anchos, y en
    /// cada uno el programa (Claude Code, por ejemplo) borraría y dibujaría toda la pantalla.
    pub fn pedir_tamano(&mut self, ctx: &egui::Context, columnas: usize, filas: usize) {
        if !std::mem::replace(&mut self.medido, true) {
            self.redimensionar(columnas, filas);
            return;
        }
        let pedido = (columnas, filas);
        if pedido == (self.grilla.columnas, self.grilla.filas) {
            self.tamano_pendiente = None;
            return;
        }
        let desde = match self.tamano_pendiente {
            Some((tamano, desde)) if tamano == pedido => desde,
            _ => {
                let ahora = Instant::now();
                self.tamano_pendiente = Some((pedido, ahora));
                ahora
            }
        };
        let espera = if ctx.input(|i| i.pointer.any_down()) {
            TAMANO_ESTABLE_ARRASTRANDO
        } else {
            TAMANO_ESTABLE
        };
        match espera.checked_sub(desde.elapsed()) {
            Some(falta) if !falta.is_zero() => ctx.request_repaint_after(falta),
            _ => {
                self.tamano_pendiente = None;
                self.redimensionar(columnas, filas);
            }
        }
    }

    fn redimensionar(&mut self, columnas: usize, filas: usize) {
        self.grilla.redimensionar(columnas, filas);
        if let Some(sesion) = &self.sesion {
            sesion.redimensionar(columnas as u16, filas as u16);
        }
    }

    /// Envía al shell el ratón y la rueda que la vista recogió en este cuadro.
    pub fn enviar_salida_de_vista(&mut self) {
        if self.vista.salida.is_empty() {
            return;
        }
        let salida = std::mem::take(&mut self.vista.salida);
        if let Some(sesion) = &mut self.sesion {
            sesion.escribir(&salida);
        }
    }

    /// Teclado, copiar y pegar: solo debe llamarse en el panel que tiene el foco. Devuelve un
    /// mensaje para el usuario si algo no se pudo pegar.
    /// Lo que además llegue a otros paneles queda en `replica`.
    pub fn enviar_entrada(&mut self, ctx: &egui::Context, revisar_pegado: bool) -> Option<String> {
        let hay_seleccion = self.grilla.hay_seleccion();
        let cursor_aplicacion = self.grilla.teclas_cursor_aplicacion;
        let retroceso = entrada::Retroceso::de(&self.perfil);
        let mut entrada = ctx.input(|i| {
            entrada::interpretar(&i.events, hay_seleccion, cursor_aplicacion, retroceso)
        });
        // Clic derecho, como en Windows Terminal: con selección la copia; sin ella, pega.
        if std::mem::take(&mut self.vista.clic_derecho) {
            if hay_seleccion {
                entrada.copiar = true;
            } else {
                entrada.pegar_del_portapapeles = true;
            }
        }

        let pagina = self.grilla.filas.saturating_sub(1).max(1) as isize;
        self.grilla.desplazar_vista(entrada.paginas * pagina);

        if entrada.copiar {
            if let Some(texto) = self.grilla.texto_seleccionado() {
                ctx.copy_text(texto);
            }
            self.grilla.limpiar_seleccion();
        }

        let mut replica = Replica {
            hay_seleccion,
            textos: Vec::new(),
        };
        if self.esperando_reconexion {
            if entrada.bytes.contains(&b'\r') {
                self.reconectar();
            }
            // Los demás paneles siguen conectados.
            self.replica = Some(replica);
            return None;
        }
        let mut bytes = entrada.bytes;
        let con_corchetes = self.grilla.pegado_con_corchetes;
        let mut textos = entrada.pegar;
        let mut imagen = entrada
            .pegar_imagen
            .as_deref()
            .map(pegado::Contenido::de_egui);
        if entrada.pegar_del_portapapeles {
            match pegado::leer() {
                Some(pegado::Contenido::Texto(texto)) => textos.push(texto),
                otro => imagen = otro.or(imagen),
            }
        }
        // Una terminal solo recibe texto: de una imagen se pega la ruta del archivo.
        let mut nota = None;
        if let Some(contenido) = imagen {
            match self.en_texto(ctx, contenido) {
                Ok(texto) => textos.extend(texto),
                Err(error) => nota = Some(error),
            }
        }
        // A un agente o a un editor se le pega texto que habla de comandos, no para ejecutarlo.
        let revisar = revisar_pegado && self.agente.is_none() && !self.grilla.en_alterna();
        for texto in textos {
            let hallazgos = if revisar {
                riesgos::revisar(&texto)
            } else {
                Vec::new()
            };
            if !hallazgos.is_empty() {
                self.pegado_en_duda = Some(PegadoEnDuda {
                    se_ejecuta: !con_corchetes && texto.contains(['\n', '\r']),
                    texto,
                    hallazgos,
                });
                continue;
            }
            bytes.extend(entrada::preparar_pegado(&texto, con_corchetes));
            replica.textos.push(texto);
        }
        self.replica = Some(replica);

        if !bytes.is_empty() {
            self.vista.actividad = ctx.input(|i| i.time);
            self.escribir(&bytes);
        }
        nota
    }

    /// Lo mismo que se escribió en el panel con foco, con las teclas y el pegado que use este.
    pub fn replicar(&mut self, ctx: &egui::Context, replica: &Replica) {
        if self.esperando_reconexion || self.pegado_en_duda.is_some() {
            return;
        }
        let cursor_aplicacion = self.grilla.teclas_cursor_aplicacion;
        let retroceso = entrada::Retroceso::de(&self.perfil);
        let mut bytes = ctx
            .input(|i| {
                let seleccion = replica.hay_seleccion;
                entrada::interpretar(&i.events, seleccion, cursor_aplicacion, retroceso)
            })
            .bytes;
        for texto in &replica.textos {
            let con_corchetes = self.grilla.pegado_con_corchetes;
            bytes.extend(entrada::preparar_pegado(texto, con_corchetes));
        }
        if !bytes.is_empty() {
            self.escribir(&bytes);
        }
    }

    /// Escribe como si fuera el usuario: la vista vuelve a la pantalla en vivo y se quita la
    /// selección.
    fn escribir(&mut self, bytes: &[u8]) {
        self.grilla.ir_al_final();
        self.grilla.limpiar_seleccion();
        if let Some(sesion) = &mut self.sesion {
            self.hubo_entrada = true;
            sesion.escribir(bytes);
        }
    }

    /// Escribe un comando guardado. `false` si la terminal no puede recibirlo.
    pub fn escribir_comando(&mut self, comando: &str, ejecutar: bool) -> bool {
        if self.sesion.is_none() || self.esperando_reconexion || self.pegado_en_duda.is_some() {
            return false;
        }
        let con_corchetes = self.grilla.pegado_con_corchetes;
        let mut bytes = entrada::preparar_pegado(comando, con_corchetes);
        if ejecutar {
            bytes.push(b'\r');
        }
        self.escribir(&bytes);
        true
    }

    /// Pega el texto sin revisarlo.
    pub fn pegar(&mut self, texto: &str) {
        let con_corchetes = self.grilla.pegado_con_corchetes;
        self.escribir(&entrada::preparar_pegado(texto, con_corchetes));
    }

    /// El servidor en el que está esta terminal: el de su perfil, o el del `ssh` que se escribió.
    fn servidor(&self) -> Option<Destino> {
        self.sesion.as_ref()?;
        if self.perfil.es_ssh() {
            Destino::de_orden(&self.perfil.programa, &self.perfil.argumentos)
        } else if self.perfil.es_remoto() {
            None
        } else {
            let (programa, argumentos) = self.sesion.as_ref()?.ssh_a_mano()?;
            Destino::de_orden(&programa, &argumentos)
        }
    }

    /// El mismo, para mirarlo en cada cuadro: buscar el `ssh` escrito a mano recorre los procesos.
    pub fn servidor_reciente(&mut self) -> Option<Destino> {
        const VALE: Duration = Duration::from_secs(2);
        match &self.servidor_visto {
            Some((cuando, servidor)) if cuando.elapsed() < VALE => servidor.clone(),
            _ => {
                let servidor = self.servidor();
                self.servidor_visto = Some((Instant::now(), servidor.clone()));
                servidor
            }
        }
    }

    /// `None` si la ruta se sabrá después de enviarlo al servidor.
    fn en_texto(
        &mut self,
        ctx: &egui::Context,
        contenido: pegado::Contenido,
    ) -> Result<Option<String>, String> {
        if let Some(destino) = self.servidor() {
            if self.envio.is_some() {
                return Err("Espera a que termine el envío anterior.".to_owned());
            }
            self.envio = Some(Envio::nuevo(ctx, destino, contenido.en_archivos()?)?);
            return Ok(None);
        }
        if self.perfil.es_remoto() {
            return Err("No se pegó: el otro equipo no puede abrir archivos de este.".to_owned());
        }
        contenido.en_texto(&self.perfil.programa).map(Some)
    }

    /// Escribe la ruta de lo que ya llegó al servidor. Devuelve lo que haya que contar.
    pub fn revisar_envio(&mut self, ctx: &egui::Context) -> Option<String> {
        let resultado = match self.envio.as_mut()?.revisar(ctx)? {
            envio::Estado::Enviando(texto) => return Some(texto),
            envio::Estado::Terminado(resultado) => resultado,
        };
        let destino = self.envio.take()?.destino.clone();
        match resultado {
            // Mientras tanto se pudo salir del servidor: ahí la ruta no serviría.
            Ok(rutas) if self.esperando_reconexion || self.servidor() != Some(destino) => {
                Some(format!("Enviado: {rutas}"))
            }
            Ok(rutas) => {
                self.pegar(&rutas);
                Some("Enviado.".to_owned())
            }
            Err(error) => Some(error),
        }
    }

    /// Escribe las rutas de unos archivos soltados sobre el panel. Devuelve un mensaje si no se pudo.
    pub fn pegar_archivos(&mut self, ctx: &egui::Context, rutas: Vec<PathBuf>) -> Option<String> {
        self.sesion.as_ref()?;
        match self.en_texto(ctx, pegado::Contenido::Archivos(rutas)) {
            Ok(texto) => {
                if let Some(texto) = texto {
                    self.pegar(&texto);
                }
                None
            }
            Err(error) => Some(error),
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_orden_para_ir_a_una_carpeta_no_ejecuta_su_nombre() {
        let ir = |programa, carpeta| orden_para_ir_a(programa, carpeta);
        assert_eq!(
            ir("pwsh.exe", "D:/a $(calc) 'b’").as_deref(),
            Some("Set-Location -LiteralPath 'D:/a $(calc) ''b’’'")
        );
        assert_eq!(
            ir("cmd.exe", "D:/a & b").as_deref(),
            Some("cd /d \"D:/a & b\"")
        );
        assert_eq!(ir("cmd.exe", "D:/%PATH%"), None);
        assert_eq!(ir("pwsh.exe", "D:/a\rb"), None);
        assert_eq!(ir("bash.exe", "D:/a"), None);
    }

    #[test]
    fn un_panel_oculto_redibuja_poco_salvo_que_su_programa_este_detenido() {
        let ms = |prisa, a_la_vista| espera_para_redibujar(prisa, a_la_vista).as_millis();
        assert!(ms(Prisa::Normal, false) >= 200 && ms(Prisa::Rafaga, false) >= 200);
        assert!(ms(Prisa::Urgente, false) <= 1);
        // Nunca cero: egui dibujaría dos veces.
        assert_eq!(ms(Prisa::Normal, true), 1);
    }
}
