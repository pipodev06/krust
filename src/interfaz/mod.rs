//! Ventana: pestañas, paneles divididos, barra de estado y atajos.

mod actualizar;
mod agentes;
mod ajustes;
mod arbol_git;
mod atajos;
mod avisos;
mod bloques;
mod botones;
mod buscar_ajuste;
mod busqueda;
mod comandos;
mod comparar;
mod consulta;
mod dialogo;
mod discos;
mod disposicion;
mod enlaces;
mod entrada;
mod envio;
mod explorador;
mod explorador_remoto;
mod fuentes;
mod gestor_ssh;
mod git;
mod glifos;
mod guardados;
mod importar;
mod lateral;
mod lista_avisos;
mod monitor;
mod panel;
mod pegado;
mod proyectos;
mod puertos;
mod raton;
mod resaltado;
mod salida;
mod servidores;
pub mod tema;
mod ventanas;
mod visor;
pub use atajos::validar as validar_atajos;
pub use enlaces::es_de_red;
pub use tema::{es_color_valido, es_esquema};
pub use ventanas::{Ventanas, base_de_ventana};
mod vista_terminal;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::administrador;
use crate::argumentos::Argumentos;
use crate::clave;
use crate::configuracion::llaves;
use crate::configuracion::servidores::Servidor;
use crate::configuracion::{
    AbrirArchivos, AnchoPestanas, ColoresPestanas, Conexion, Configuracion, Perfil, QuitarAvisos,
    falta_powershell_7,
};
use crate::guardados::Guardado;
use crate::proyectos::Proyecto;
use crate::riesgos;
use crate::sesion::{Guardian, NodoGuardado, PestanaGuardada, Sesion};
use agentes::Cuenta;
use atajos::{Orden, Tabla};
use consulta::Consulta;
use dialogo::Dialogo;
use disposicion::{Eje, Nodo};
use enlaces::Destino;
use envio::Envio;
use panel::Actividad;
use panel::Panel;
use ventanas::Mudanza;
use visor::Visor;

/// Pestañas que no son de una terminal. Hay una de cada una como mucho.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Especial {
    Ajustes,
    Monitor,
    Avisos,
    Ssh,
}

impl Especial {
    fn nombre(self) -> &'static str {
        match self {
            Self::Ajustes => "Ajustes",
            Self::Monitor => "Monitor",
            Self::Avisos => "Avisos",
            Self::Ssh => "SSH",
        }
    }

    /// El elegido en Ajustes; ninguno si se ve como las demás.
    fn color(self, c: &ColoresPestanas) -> Option<egui::Color32> {
        tema::color_de_texto(match self {
            Self::Ajustes => &c.ajustes,
            Self::Monitor => &c.monitor,
            Self::Avisos => &c.avisos,
            Self::Ssh => &c.ssh,
        })
    }

    /// Su única hoja, que no corresponde a ningún panel.
    fn hoja(self) -> usize {
        match self {
            Self::Ajustes => SIN_PANEL,
            Self::Monitor => SIN_PANEL - 1,
            Self::Avisos => SIN_PANEL - 2,
            Self::Ssh => SIN_PANEL - 3,
        }
    }
}

/// Una pestaña: sus paneles repartidos en un árbol y cuál tiene el foco.
struct Pestana {
    /// Identificador fijo: la posición cambia al mover o cerrar pestañas.
    id: usize,
    nodo: Nodo,
    enfocado: usize,
    /// Es una pestaña de Krust, sin shell.
    especial: Option<Especial>,
    /// Panel que ocupa toda la pestaña mientras los demás siguen vivos pero ocultos.
    ampliado: Option<usize>,
    /// Lo que se escribe va a todos sus paneles.
    en_todos: bool,
    /// Nombre puesto por el usuario; sin él, el título sale de la carpeta o del programa.
    nombre: Option<String>,
}

/// Lo que corre en los paneles y lo que de eso parece peligroso, con el proceso de su panel.
#[derive(Default)]
struct EnPaneles {
    examen: crate::pty::Examen,
    riesgos: Vec<(crate::pty::Lanzado, riesgos::Hallazgo)>,
}

/// Una pestaña camino a otra ventana, con sus paneles vivos.
struct Traslado {
    pestana: Pestana,
    paneles: Vec<(usize, Panel)>,
    visores: Vec<(usize, Visor)>,
    /// Lo que su ventana ya miró, para no repetir los avisos de riesgo en la otra.
    procesos_vistos: HashSet<u32>,
    riesgos_avisados: HashMap<(usize, riesgos::Tipo), Instant>,
}

/// Siguiente identificador de panel o pestaña. Es común a todas las ventanas para que al pasar de
/// una a otra no coincidan.
static SIGUIENTE_ID: AtomicUsize = AtomicUsize::new(0);

/// Cuánto hay que alejar una pestaña de la barra para sacarla de la ventana.
const DISTANCIA_PARA_SEPARAR: f32 = 40.0;

/// Identificador de hoja que no corresponde a ningún panel (la pestaña de ajustes).
const SIN_PANEL: usize = usize::MAX;

/// Cada cuánto se escribe la sesión, como mucho, mientras hay cambios.
const PAUSA_DE_GUARDADO: Duration = Duration::from_secs(2);

/// Tiempo que cada cuadro dedica, como mucho, a procesar la salida de los shells.
const TIEMPO_DE_LECTURA: Duration = Duration::from_millis(12);

/// Lo que ocupan los botones a la derecha de las pestañas, con algo de barra libre para arrastrar
/// la ventana.
const ANCHO_DE_BOTONES: f32 = 442.0;

/// Uno de los que se pueden ocultar, con su separación.
const ANCHO_DE_UN_BOTON: f32 = 36.0;

/// Ventana desde la que cabe también el de buscar.
const ANCHO_CON_LUPA: f32 = 620.0;

/// Cada cuánto se vuelven a consultar los perfiles que se muestran.
const VIGENCIA_DE_PERFILES: Duration = Duration::from_secs(5);

/// Cuánto se ve una nota en la barra de estado.
const DURACION_DE_NOTA: Duration = Duration::from_secs(6);
const NOTA_INICIAL: Duration = Duration::from_secs(20);

/// Todo lo que se decide antes de abrir la ventana.
pub struct Inicio {
    pub configuracion: Configuracion,
    /// Problema al leer la configuración o la sesión.
    pub aviso: Option<String>,
    pub argumentos: Argumentos,
    /// Solo lo tiene la ventana encargada de guardar la sesión.
    pub guardian: Option<Guardian>,
    pub anterior: Option<Sesion>,
    /// Todavía no había configuración: es la primera vez que se abre.
    pub primera_vez: bool,
}

/// Una ventana: pestañas con paneles, cada uno con su shell.
pub struct AplicacionKrust {
    configuracion: Configuracion,
    paneles: HashMap<usize, Panel>,
    /// Archivos abiertos: ocupan un lugar en las pestañas, como los paneles.
    visores: HashMap<usize, Visor>,
    pestanas: Vec<Pestana>,
    activa: usize,
    /// Mensaje de la configuración (error al leerla), para la barra de estado.
    aviso: Option<String>,
    /// Última pestaña activa que dibujó la barra.
    pestana_mostrada: Option<usize>,
    /// Perfiles disponibles y cuándo se consultaron: leerlos recorre el PATH y `~/.ssh`.
    perfiles: Option<(Instant, Arc<[Perfil]>)>,
    /// Información pasajera para la barra de estado y hasta cuándo se ve.
    nota: Option<(String, Instant)>,
    /// Terminal cuyo último comando pidió permisos de administrador.
    pide_administrador: Option<usize>,
    /// Lo que respondió Windows al abrir una ventana de administrador, si no se abrió.
    elevando: Option<Consulta<String>>,
    titulo_aplicado: String,
    ajustes: ajustes::Ajustes,
    /// El teclado es del panel lateral hasta Escape, un clic fuera o elegir algo.
    teclado_en_lateral: bool,
    /// Panel que tenía el foco en el cuadro anterior.
    foco_anterior: usize,
    /// Panel al que se avisó por última vez que tenía el foco (modo 1004).
    foco_reportado: Option<usize>,
    /// Botón «▾» sobre el que está abierto el menú de perfiles, si lo está.
    menu_perfiles: Option<egui::Rect>,
    atajos: Tabla,
    lateral: lateral::Lateral,
    /// Cierre pendiente de que el usuario lo confirme.
    confirmacion: Option<Confirmacion>,
    /// El diálogo de la versión nueva está abierto, y si se pidió instalarla.
    actualizar: actualizar::Actualizar,
    instalar_actualizacion: bool,
    /// Paleta de comandos abierta.
    paleta_comandos: Option<comandos::Paleta>,
    renombrando: Option<Renombrado>,
    /// Pestañas cerradas en esta ventana que se pueden reabrir; la última, al final.
    cerradas: Vec<(Instant, PestanaGuardada)>,
    lista_avisos: lista_avisos::ListaDeAvisos,
    monitor: monitor::Monitor,
    /// Proyectos guardados, leídos al abrir la paleta o el menú de perfiles.
    proyectos: Vec<Proyecto>,
    dialogo_proyecto: Option<proyectos::Dialogo>,
    /// Comandos guardados que ofrece el buscador general, y su diálogo.
    guardados: Vec<Guardado>,
    dialogo_guardados: Option<guardados::Dialogo>,
    dialogo_importar: Option<importar::Dialogo>,
    /// El de cada pestaña: se ve en la que se abrió y no impide usar las demás.
    dialogos_servidor: HashMap<usize, servidores::Dialogo>,
    gestor_ssh: gestor_ssh::Gestor,
    /// Programas que cuelgan de los shells al pedir cerrar, para mostrarlos en el aviso.
    en_uso: Vec<EnUso>,
    /// La confirmación pendiente es de una pestaña que no se ve.
    confirmacion_oculta: bool,
    /// El usuario la cerró y, si hacía falta, lo confirmó.
    cerrada: bool,
    /// Hay más ventanas de Krust abiertas.
    hay_otras: bool,
    /// Pestaña que se quiere llevar a otra ventana.
    mudanza: Option<Mudanza>,
    /// Se guardaron ajustes que las demás ventanas aún no tienen.
    configuracion_cambiada: bool,
    /// Última vez que tuvo el foco.
    enfocada_en: Instant,
    /// Centro horizontal de cada pestaña en la barra.
    centros: Vec<f32>,
    /// Consulta en marcha de los programas de cada shell, y cuándo se hizo la última.
    procesos: Option<Consulta<EnPaneles>>,
    procesos_en: Instant,
    /// Procesos que ya se revisaron.
    procesos_vistos: HashSet<u32>,
    /// Cuándo se avisó por última vez de cada riesgo en cada panel.
    riesgos_avisados: HashMap<(usize, riesgos::Tipo), Instant>,
    /// Procesos ya mirados en la ventana de la que vino una pestaña.
    vistos_en_otra: HashSet<u32>,
    /// Pestaña de la última terminal que se vio: ahí se abren los archivos elegidos desde otras.
    ultima_terminal: usize,
    /// Sesiones de esta ventana en este cuadro, y las que tienen un agente.
    filas: Vec<lateral::FilaSesion>,
    agentes: Vec<lateral::FilaSesion>,
    /// Agentes de las demás ventanas.
    agentes_de_otras: Vec<lateral::FilaSesion>,
    /// Panel de otra ventana al que hay que ir.
    salto: Option<usize>,
    /// La ventana está minimizada o tapada: sus paneles despiertan a la principal.
    oculta: bool,
}

/// Una pestaña a la que se le está cambiando el nombre.
struct Renombrado {
    /// Identificador de la pestaña.
    pestana: usize,
    texto: String,
    /// El que tenía al abrirse.
    inicial: String,
    /// Recién abierto: falta darle el teclado.
    nuevo: bool,
}

/// Lo que hay en uso en una pestaña.
struct EnUso {
    pestana: String,
    /// Vacío si solo hay salida escribiéndose o una conexión.
    programas: Vec<String>,
    /// Archivos del visor con cambios.
    sin_guardar: Vec<String>,
}

impl EnUso {
    fn que(&self) -> String {
        let mut partes = self.programas.clone();
        partes.extend(self.sin_guardar.iter().map(|a| format!("{a} sin guardar")));
        if partes.is_empty() {
            "en uso".to_owned()
        } else {
            partes.join(", ")
        }
    }
}

/// Dónde se centran los diálogos.
#[derive(Clone, Copy)]
struct Zonas {
    /// Todo menos la barra de pestañas, para que la ventana se pueda seguir moviendo.
    ventana: egui::Rect,
    /// El contenido de la pestaña activa.
    pestana: egui::Rect,
}

/// Qué se quiere cerrar cuando se pide confirmación.
#[derive(Clone, Copy, PartialEq)]
enum Confirmacion {
    Ventana,
    /// Identificador de la pestaña, no su posición.
    Pestana(usize),
    /// Todas menos esa.
    Demas(usize),
    Panel(usize),
}

/// Botones de la ventana, que dibujamos nosotros porque no usa el marco del sistema.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Minimizar,
    Maximizar,
    Cerrar,
}

fn dibujar_control(
    pintor: &egui::Painter,
    centro: egui::Pos2,
    control: Control,
    maximizada: bool,
    color: egui::Color32,
) {
    let trazo = egui::Stroke::new(1.0, color);
    let r = 5.0;
    match control {
        Control::Minimizar => {
            pintor.line_segment(
                [centro + egui::vec2(-r, 0.0), centro + egui::vec2(r, 0.0)],
                trazo,
            );
        }
        Control::Maximizar if maximizada => {
            let atras =
                egui::Rect::from_center_size(centro + egui::vec2(1.5, -1.5), egui::vec2(8.0, 8.0));
            let frente =
                egui::Rect::from_center_size(centro + egui::vec2(-1.0, 1.0), egui::vec2(8.0, 8.0));
            pintor.rect_stroke(atras, 0.0, trazo, egui::StrokeKind::Middle);
            pintor.rect_filled(frente, 0.0, egui::Color32::TRANSPARENT);
            pintor.rect_stroke(frente, 0.0, trazo, egui::StrokeKind::Middle);
        }
        Control::Maximizar => {
            pintor.rect_stroke(
                egui::Rect::from_center_size(centro, egui::vec2(10.0, 10.0)),
                0.0,
                trazo,
                egui::StrokeKind::Middle,
            );
        }
        Control::Cerrar => {
            pintor.line_segment(
                [centro + egui::vec2(-r, -r), centro + egui::vec2(r, r)],
                trazo,
            );
            pintor.line_segment(
                [centro + egui::vec2(-r, r), centro + egui::vec2(r, -r)],
                trazo,
            );
        }
    }
}

impl AplicacionKrust {
    pub fn nueva(contexto: &egui::Context, inicio: Inicio) -> Self {
        let Inicio {
            configuracion,
            mut aviso,
            argumentos,
            guardian: _,
            anterior,
            primera_vez,
        } = inicio;
        tema::aplicar(contexto, &configuracion);
        tema::mostrar_lo_pulsable(contexto);
        // El zoom de la fuente lo manejamos nosotros; el de egui escalaría toda la interfaz.
        contexto.options_mut(|o| o.zoom_with_keyboard = false);
        if let Some(error) = cargar_fuente(contexto, &configuracion.fuente) {
            aviso.get_or_insert(error);
        }
        let mut aplicacion = Self::vacia(configuracion);
        aplicacion.aviso = aviso;
        if primera_vez && falta_powershell_7() {
            contexto.request_repaint_after(NOTA_INICIAL);
            aplicacion.nota = Some((
                "Se recomienda PowerShell 7: en Ajustes, sección Terminal, está cómo instalarlo."
                    .to_owned(),
                Instant::now() + NOTA_INICIAL,
            ));
        }
        if let Some(sesion) = anterior {
            aplicacion.recuperar(contexto, &sesion);
        }
        if aplicacion.pestanas.is_empty() {
            aplicacion.abrir_lo_pedido(contexto, argumentos);
        }
        aplicacion
    }

    /// Ventana todavía sin pestañas.
    fn vacia(configuracion: Configuracion) -> Self {
        let mut ajustes = ajustes::Ajustes::default();
        ajustes.archivo_leido();
        Self {
            atajos: Tabla::nueva(&configuracion.atajos),
            lateral: lateral::Lateral::nuevo(configuracion.panel_lateral),
            configuracion,
            paneles: HashMap::new(),
            visores: HashMap::new(),
            pestanas: Vec::new(),
            activa: 0,
            aviso: None,
            pestana_mostrada: None,
            perfiles: None,
            nota: None,
            pide_administrador: None,
            elevando: None,
            titulo_aplicado: String::new(),
            ajustes,
            teclado_en_lateral: false,
            foco_anterior: 0,
            foco_reportado: None,
            menu_perfiles: None,
            confirmacion: None,
            actualizar: actualizar::Actualizar::default(),
            instalar_actualizacion: false,
            paleta_comandos: None,
            renombrando: None,
            cerradas: Vec::new(),
            lista_avisos: lista_avisos::ListaDeAvisos::default(),
            monitor: monitor::Monitor::default(),
            proyectos: Vec::new(),
            dialogo_proyecto: None,
            guardados: Vec::new(),
            dialogo_guardados: None,
            dialogo_importar: None,
            dialogos_servidor: HashMap::new(),
            gestor_ssh: gestor_ssh::Gestor::default(),
            en_uso: Vec::new(),
            confirmacion_oculta: false,
            cerrada: false,
            hay_otras: false,
            mudanza: None,
            configuracion_cambiada: false,
            enfocada_en: Instant::now(),
            centros: Vec::new(),
            procesos: None,
            procesos_en: Instant::now(),
            procesos_vistos: HashSet::new(),
            riesgos_avisados: HashMap::new(),
            vistos_en_otra: HashSet::new(),
            ultima_terminal: 0,
            filas: Vec::new(),
            agentes: Vec::new(),
            agentes_de_otras: Vec::new(),
            salto: None,
            oculta: false,
        }
    }

    /// Ya no tiene nada que mostrar, o el usuario la cerró.
    fn termino(&self) -> bool {
        self.cerrada || self.pestanas.is_empty()
    }

    /// Saca una pestaña con sus paneles, que siguen funcionando.
    fn extraer(&mut self, id: usize) -> Option<Traslado> {
        let indice = self.posicion_de(id)?;
        if self.pestanas[indice].especial.is_some() {
            return None;
        }
        let pestana = self.pestanas.remove(indice);
        if self.activa > indice || self.activa >= self.pestanas.len() {
            self.activa = self.activa.saturating_sub(1);
        }
        let mut paneles = Vec::new();
        let mut visores = Vec::new();
        for id in pestana.nodo.hojas() {
            if let Some(visor) = self.visores.remove(&id) {
                visores.push((id, visor));
            }
            if let Some(mut panel) = self.paneles.remove(&id) {
                if self.foco_reportado == Some(id) {
                    panel.avisar_foco(false);
                    self.foco_reportado = None;
                }
                paneles.push((id, panel));
            }
        }
        Some(Traslado {
            pestana,
            paneles,
            visores,
            procesos_vistos: self.procesos_vistos.clone(),
            riesgos_avisados: self.riesgos_avisados.clone(),
        })
    }

    /// La ventana se cierra: sus avisos ya no llevan a ninguna terminal.
    fn soltar_avisos(&self) {
        for id in self.paneles.keys() {
            avisos::terminal_cerrada(*id);
        }
    }

    /// Recibe una pestaña de otra ventana. `ventana` es la propia.
    fn recibir(
        &mut self,
        ctx: &egui::Context,
        traslado: Traslado,
        ventana: egui::ViewportId,
        posicion: usize,
    ) {
        let posicion = posicion.min(self.pestanas.len());
        self.pestanas.insert(posicion, traslado.pestana);
        self.activa = posicion;
        self.paneles.extend(traslado.paneles);
        self.visores.extend(traslado.visores);
        self.vistos_en_otra.extend(&traslado.procesos_vistos);
        self.procesos_vistos.extend(traslado.procesos_vistos);
        self.riesgos_avisados.extend(traslado.riesgos_avisados);
        self.pasar_a(ctx, ventana);
    }

    /// La salida de los paneles pide un cuadro de `ventana`.
    fn despertar_a(&mut self, ventana: egui::ViewportId) {
        for panel in self.paneles.values_mut() {
            panel.pasar_a(ventana);
        }
    }

    /// Lo que otras ventanas muestran de los agentes de esta.
    fn resumen_de_agentes(&self) -> Vec<(usize, lateral::Estado)> {
        self.agentes.iter().map(|f| (f.panel, f.estado)).collect()
    }

    /// Anota los agentes de las demás ventanas. Devuelve `true` si cambió algo que se ve.
    fn tomar_agentes_de_otras(&mut self, filas: Vec<lateral::FilaSesion>) -> bool {
        let visto = |f: &[lateral::FilaSesion]| -> Vec<_> {
            let datos = f.iter().map(|f| (f.panel, f.estado, f.titulo.clone()));
            datos.collect()
        };
        let cambio = visto(&filas) != visto(&self.agentes_de_otras);
        self.agentes_de_otras = filas;
        cambio
    }

    /// Los paneles se verán desde ahora en `ventana`: es la que deben redibujar.
    fn pasar_a(&mut self, ctx: &egui::Context, ventana: egui::ViewportId) {
        self.oculta = false;
        self.despertar_a(ventana);
        self.titulo_aplicado.clear();
        ctx.request_repaint_of(ventana);
    }

    /// Lugar que le toca a una pestaña soltada a esa altura de la barra.
    fn posicion_para(&self, x: f32) -> usize {
        self.centros.iter().filter(|centro| **centro < x).count()
    }

    /// Primera pestaña, con la carpeta y el perfil de la línea de comandos si se indicaron.
    fn abrir_lo_pedido(&mut self, ctx: &egui::Context, argumentos: Argumentos) {
        if let Some(aviso) = argumentos.aviso {
            self.aviso = Some(aviso);
        }
        let mut perfil = self.configuracion.perfil_por_defecto();
        if let Some(nombre) = argumentos.perfil {
            match self.configuracion.perfil_llamado(&nombre) {
                Some(pedido) => perfil = pedido,
                None => self.aviso = Some(format!("No existe el perfil «{nombre}».")),
            }
        }
        self.agregar_pestana(ctx, perfil, argumentos.carpeta);
    }

    /// Vuelve a abrir las pestañas de la sesión anterior.
    fn recuperar(&mut self, ctx: &egui::Context, sesion: &Sesion) {
        let perfiles = self.configuracion.perfiles_conocidos();
        for guardada in &sesion.pestanas {
            let pestana = self.recuperar_pestana(ctx, guardada, &perfiles);
            self.pestanas.push(pestana);
        }
        self.activa = sesion.activa.min(self.pestanas.len().saturating_sub(1));
    }

    /// Vuelve a abrir sus terminales, en las mismas carpetas.
    fn recuperar_pestana(
        &mut self,
        ctx: &egui::Context,
        guardada: &PestanaGuardada,
        perfiles: &[Perfil],
    ) -> Pestana {
        let nodo = self.recuperar_nodo(ctx, &guardada.contenido, perfiles);
        let hojas = nodo.hojas();
        Pestana {
            id: Self::nuevo_id(),
            enfocado: *hojas.get(guardada.enfocado).unwrap_or(&hojas[0]),
            nodo,
            especial: None,
            ampliado: None,
            en_todos: false,
            nombre: guardada.nombre.clone(),
        }
    }

    /// Reabre la última pestaña que se cerró. Los programas que tenía no vuelven.
    fn reabrir_pestana(&mut self, ctx: &egui::Context) {
        let Some((_, guardada)) = self.cerradas.pop() else {
            self.mostrar_nota(ctx, "No hay pestañas cerradas que reabrir.");
            return;
        };
        let perfiles = self.configuracion.perfiles_conocidos();
        let pestana = self.recuperar_pestana(ctx, &guardada, &perfiles);
        self.pestanas.push(pestana);
        self.activa = self.pestanas.len() - 1;
    }

    /// Abre al lado otra pestaña con las mismas carpetas y divisiones.
    fn duplicar_pestana(&mut self, ctx: &egui::Context, indice: usize) {
        let Some(guardada) = self
            .pestanas
            .get(indice)
            .and_then(|p| self.guardar_pestana(p))
        else {
            return;
        };
        let mut perfiles = self.configuracion.perfiles_conocidos();
        // Uno que ya se quitó de la lista sigue abierto aquí.
        for id in self.pestanas[indice].nodo.hojas() {
            if let Some(panel) = self.paneles.get(&id)
                && !perfiles.iter().any(|p| p.nombre == panel.perfil.nombre)
            {
                perfiles.push(panel.perfil.clone());
            }
        }
        let pestana = self.recuperar_pestana(ctx, &guardada, &perfiles);
        self.pestanas.insert(indice + 1, pestana);
        self.activa = indice + 1;
    }

    fn recuperar_nodo(
        &mut self,
        ctx: &egui::Context,
        guardado: &NodoGuardado,
        perfiles: &[Perfil],
    ) -> Nodo {
        match guardado {
            NodoGuardado::Panel { perfil, carpeta } => {
                let perfil = match perfiles.iter().find(|p| p.nombre == *perfil) {
                    Some(encontrado) => encontrado.clone(),
                    None => {
                        self.aviso = Some(format!(
                            "El perfil «{perfil}» ya no existe; se usó el predeterminado."
                        ));
                        self.configuracion.perfil_por_defecto()
                    }
                };
                let panel = if perfil.es_remoto() {
                    Panel::en_espera(ctx, &self.configuracion, perfil)
                } else {
                    let carpeta = (!carpeta.is_empty()).then(|| carpeta.clone());
                    Panel::nuevo(ctx, &self.configuracion, perfil, carpeta)
                };
                let id = Self::nuevo_id();
                self.paneles.insert(id, panel);
                Nodo::Hoja(id)
            }
            NodoGuardado::Division {
                lado_a_lado,
                proporcion,
                primero,
                segundo,
            } => {
                let mut nodo = Nodo::Division {
                    eje: if *lado_a_lado {
                        Eje::Horizontal
                    } else {
                        Eje::Vertical
                    },
                    proporcion: 0.5,
                    primero: Box::new(self.recuperar_nodo(ctx, primero, perfiles)),
                    segundo: Box::new(self.recuperar_nodo(ctx, segundo, perfiles)),
                };
                // Pasa por el mismo límite que al arrastrar la barra.
                nodo.fijar_proporcion(&[], *proporcion);
                nodo
            }
        }
    }

    /// Las pestañas tal como se guardarían y cuál de ellas está a la vista.
    fn pestanas_guardadas(&self) -> (Vec<PestanaGuardada>, usize) {
        let mut activa = 0;
        let mut pestanas = Vec::new();
        for (indice, pestana) in self.pestanas.iter().enumerate() {
            if indice == self.activa {
                activa = pestanas.len();
            }
            pestanas.extend(self.guardar_pestana(pestana));
        }
        activa = activa.min(pestanas.len().saturating_sub(1));
        (pestanas, activa)
    }

    /// `None` si en la pestaña solo quedan archivos abiertos o los ajustes.
    fn guardar_pestana(&self, pestana: &Pestana) -> Option<PestanaGuardada> {
        let contenido = self.guardar_nodo(&pestana.nodo)?;
        let mut hojas = pestana.nodo.hojas();
        hojas.retain(|id| self.paneles.contains_key(id));
        let enfocado = hojas.iter().position(|id| *id == pestana.enfocado);
        Some(PestanaGuardada {
            nombre: pestana.nombre.clone(),
            enfocado: enfocado.unwrap_or(0),
            contenido,
        })
    }

    /// Solo las terminales: los archivos abiertos y los ajustes no se guardan.
    fn guardar_nodo(&self, nodo: &Nodo) -> Option<NodoGuardado> {
        match nodo {
            Nodo::Hoja(id) => {
                let panel = self.paneles.get(id)?;
                Some(NodoGuardado::Panel {
                    perfil: panel.perfil.nombre.clone(),
                    carpeta: panel.carpeta().unwrap_or_default(),
                })
            }
            Nodo::Division {
                eje,
                proporcion,
                primero,
                segundo,
            } => match (self.guardar_nodo(primero), self.guardar_nodo(segundo)) {
                (Some(primero), Some(segundo)) => Some(NodoGuardado::Division {
                    lado_a_lado: *eje == Eje::Horizontal,
                    proporcion: *proporcion,
                    primero: Box::new(primero),
                    segundo: Box::new(segundo),
                }),
                (uno, otro) => uno.or(otro),
            },
        }
    }

    /// Identificador sin usar, para un panel o una pestaña.
    fn nuevo_id() -> usize {
        SIGUIENTE_ID.fetch_add(1, Ordering::Relaxed)
    }

    /// Posición actual de la pestaña con ese identificador, si sigue abierta.
    fn posicion_de(&self, id: usize) -> Option<usize> {
        self.pestanas.iter().position(|p| p.id == id)
    }

    fn crear_panel(
        &mut self,
        ctx: &egui::Context,
        perfil: Perfil,
        carpeta: Option<String>,
    ) -> usize {
        let id = Self::nuevo_id();
        self.paneles
            .insert(id, Panel::nuevo(ctx, &self.configuracion, perfil, carpeta));
        id
    }

    fn nueva_pestana(&mut self, ctx: &egui::Context) {
        let perfil = self.configuracion.perfil_por_defecto();
        self.nueva_pestana_con(ctx, perfil);
    }

    /// Abre una pestaña en la carpeta del perfil o, si no fija ninguna, en la personal (o en la del
    /// panel con foco, si así se eligió).
    fn nueva_pestana_con(&mut self, ctx: &egui::Context, perfil: Perfil) {
        let hereda = self.configuracion.misma_carpeta;
        let carpeta = if hereda && perfil.directorio.trim().is_empty() {
            self.carpeta_actual()
        } else {
            None
        };
        self.agregar_pestana(ctx, perfil, carpeta);
    }

    /// Abre otra ventana con permisos, en la misma carpeta. Sin perfil, usa el del panel con foco.
    fn abrir_como_administrador(&mut self, ctx: &egui::Context, perfil: Option<&Perfil>) {
        if administrador::es_administrador() {
            self.mostrar_nota(ctx, "Esta ventana ya es de administrador.");
            return;
        }
        let enfocado = self.pestanas.get(self.activa).map(|p| p.enfocado);
        let actual = enfocado.and_then(|id| self.paneles.get(&id));
        let perfil = perfil
            .or(actual.map(|p| &p.perfil))
            .filter(|p| !p.es_remoto() && p.conexion == Conexion::Programa)
            .map(|p| p.nombre.clone())
            .unwrap_or_default();
        let carpeta = self.carpeta_actual();
        self.pide_administrador = None;
        self.elevando = Some(Consulta::nueva(ctx, move || {
            administrador::abrir_krust(carpeta.as_deref(), &perfil).err()
        }));
    }

    /// Carpeta del panel con foco, si se conoce.
    fn carpeta_actual(&self) -> Option<String> {
        let pestana = self.pestanas.get(self.activa)?;
        match self.visores.get(&pestana.enfocado) {
            Some(visor) => visor.carpeta(),
            None => self.paneles.get(&pestana.enfocado)?.carpeta(),
        }
    }

    fn agregar_pestana(&mut self, ctx: &egui::Context, perfil: Perfil, carpeta: Option<String>) {
        let id = self.crear_panel(ctx, perfil, carpeta);
        let id_pestana = Self::nuevo_id();
        self.pestanas.push(Pestana {
            id: id_pestana,
            nodo: Nodo::Hoja(id),
            enfocado: id,
            especial: None,
            ampliado: None,
            en_todos: false,
            nombre: None,
        });
        self.activa = self.pestanas.len() - 1;
    }

    /// Abre la pestaña de ajustes, o va a ella si ya existe.
    fn abrir_ajustes(&mut self) {
        if self.abrir_especial(Especial::Ajustes) {
            self.ajustes.abrir(&self.configuracion);
        }
    }

    /// Va a esa pestaña. `true` si no estaba abierta.
    fn abrir_especial(&mut self, cual: Especial) -> bool {
        if let Some(indice) = self.pestanas.iter().position(|p| p.especial == Some(cual)) {
            self.activa = indice;
            return false;
        }
        let id = Self::nuevo_id();
        self.pestanas.push(Pestana {
            id,
            nodo: Nodo::Hoja(cual.hoja()),
            enfocado: cual.hoja(),
            especial: Some(cual),
            ampliado: None,
            en_todos: false,
            nombre: None,
        });
        self.activa = self.pestanas.len() - 1;
        true
    }

    /// Abre cada perfil en su pestaña, o todos en paneles de una sola, de tamaño parecido.
    fn abrir_varios(&mut self, ctx: &egui::Context, perfiles: Vec<Perfil>, en_paneles: bool) {
        let mut abiertos: Vec<usize> = Vec::new();
        for perfil in perfiles {
            let cuantos = abiertos.len();
            if !en_paneles || cuantos == 0 {
                self.nueva_pestana_con(ctx, perfil);
                abiertos.push(self.pestanas[self.activa].enfocado);
                continue;
            }
            // Cada vuelta parte en dos los que había, una vez a lo ancho y otra a lo alto.
            let vuelta = cuantos.ilog2();
            let eje = if vuelta.is_multiple_of(2) {
                Eje::Horizontal
            } else {
                Eje::Vertical
            };
            let nuevo = self.crear_panel(ctx, perfil, None);
            let partido = abiertos[cuantos - (1 << vuelta)];
            self.pestanas[self.activa].nodo.dividir(partido, eje, nuevo);
            abiertos.push(nuevo);
        }
    }

    fn dividir(&mut self, ctx: &egui::Context, eje: Eje) {
        if self.pestanas[self.activa].especial.is_some() {
            return;
        }
        self.pestanas[self.activa].ampliado = None;
        let enfocado = self.pestanas[self.activa].enfocado;
        let perfil = self
            .paneles
            .get(&enfocado)
            .map(|p| p.perfil.clone())
            .unwrap_or_else(|| self.configuracion.perfil_por_defecto());
        let carpeta = self.carpeta_actual();
        let nuevo = self.crear_panel(ctx, perfil, carpeta);
        let pestana = &mut self.pestanas[self.activa];
        if pestana.nodo.dividir(enfocado, eje, nuevo) {
            pestana.enfocado = nuevo;
        } else {
            self.paneles.remove(&nuevo);
        }
    }

    /// Abre un enlace de la terminal: lo que se pueda ver, en el visor; lo demás, fuera de Krust.
    fn abrir_destino(&mut self, ctx: &egui::Context, destino: Destino) {
        match destino {
            Destino::Archivo { ruta, linea, .. }
                if self.configuracion.visor && visor::puede_ver(&ruta) =>
            {
                self.ver_archivo(ctx, ruta, linea);
            }
            otro => self.abrir_fuera(&otro),
        }
    }

    fn abrir_fuera(&mut self, destino: &Destino) {
        if let Err(error) = enlaces::abrir(destino, &self.configuracion.editor) {
            self.aviso = Some(error);
        }
    }

    /// Muestra el archivo junto al panel con foco, o en el visor que la pestaña ya tenga.
    fn ver_archivo(&mut self, ctx: &egui::Context, ruta: PathBuf, linea: Option<u32>) {
        self.ver(ctx, visor::Origen::Local(ruta), linea);
    }

    fn ver(&mut self, ctx: &egui::Context, archivo: visor::Origen, linea: Option<u32>) {
        // Si se está editando, se vuelve a él: abrirlo otra vez perdería los cambios.
        for (indice, pestana) in self.pestanas.iter_mut().enumerate() {
            let mut hojas = pestana.nodo.hojas().into_iter();
            let editado = hojas.find(|id| {
                let visor = self.visores.get(id);
                visor.is_some_and(|v| v.sin_guardar() && v.es(&archivo))
            });
            if let Some(id) = editado {
                pestana.enfocado = id;
                pestana.ampliado = pestana.ampliado.map(|_| id);
                self.activa = indice;
                return;
            }
        }
        if self.configuracion.abrir_archivos == AbrirArchivos::Pestana {
            return self.ver_en_pestana(ctx, archivo, linea);
        }
        if self.pestanas[self.activa].especial.is_some() {
            let otra = || self.pestanas.iter().position(|p| p.especial.is_none());
            let Some(indice) = self.posicion_de(self.ultima_terminal).or_else(otra) else {
                self.mostrar_nota(ctx, "Abre una terminal para ver archivos.");
                return;
            };
            self.activa = indice;
        }
        let pestana = &mut self.pestanas[self.activa];
        pestana.ampliado = None;
        let hojas = pestana.nodo.hojas();
        let libre = |id: &usize| self.visores.get(id).is_some_and(|v| !v.sin_guardar());
        if let Some(id) = hojas.into_iter().find(libre) {
            let origen = if pestana.enfocado == id {
                self.visores[&id].origen
            } else {
                Some(pestana.enfocado)
            };
            pestana.enfocado = id;
            self.visores
                .insert(id, Visor::nuevo(ctx, archivo, linea, origen));
            return;
        }
        let origen = pestana.enfocado;
        let id = Self::nuevo_id();
        if pestana.nodo.dividir(origen, Eje::Horizontal, id) {
            pestana.enfocado = id;
            self.visores
                .insert(id, Visor::nuevo(ctx, archivo, linea, Some(origen)));
        }
    }

    /// Lo mismo, en su propia pestaña o en la que ya lo muestra.
    fn ver_en_pestana(&mut self, ctx: &egui::Context, archivo: visor::Origen, linea: Option<u32>) {
        let abierta = self.pestanas.iter().position(|p| {
            let hojas = p.nodo.hojas();
            hojas.len() == 1 && self.visores.get(&hojas[0]).is_some_and(|v| v.es(&archivo))
        });
        let visor = Visor::nuevo(ctx, archivo, linea, None);
        if let Some(indice) = abierta {
            self.activa = indice;
            self.visores.insert(self.pestanas[indice].enfocado, visor);
        } else {
            self.pestana_con_visor(visor);
        }
    }

    fn pestana_con_visor(&mut self, visor: Visor) {
        let id = Self::nuevo_id();
        self.visores.insert(id, visor);
        self.pestanas.push(Pestana {
            id: Self::nuevo_id(),
            nodo: Nodo::Hoja(id),
            enfocado: id,
            especial: None,
            ampliado: None,
            en_todos: false,
            nombre: None,
        });
        self.activa = self.pestanas.len() - 1;
    }

    /// Archivos soltados sobre la ventana: en una terminal se escribe su ruta; en el visor se abre
    /// el primero que se pueda ver.
    fn recibir_archivos(&mut self, ctx: &egui::Context) {
        if self.pestanas[self.activa].especial.is_some() {
            return;
        }
        let rutas: Vec<PathBuf> = ctx.input(|i| {
            let soltados = i.raw.dropped_files.iter().map(|a| a.path().to_path_buf());
            soltados.filter(|r| !r.as_os_str().is_empty()).collect()
        });
        if rutas.is_empty() {
            return;
        }
        let enfocado = self.pestanas[self.activa].enfocado;
        if let Some(panel) = self.paneles.get_mut(&enfocado) {
            if let Some(nota) = panel.pegar_archivos(ctx, rutas) {
                self.mostrar_nota(ctx, &nota);
            }
        } else if let Some(ruta) = rutas.into_iter().find(|r| visor::puede_ver(r)) {
            self.ver_archivo(ctx, ruta, None);
        } else {
            self.mostrar_nota(ctx, "El visor solo muestra texto e imágenes.");
        }
    }

    /// Cierra un panel; si era el último de su pestaña cierra la pestaña. Sin pestañas, la
    /// ventana se cierra (`termino`).
    fn cerrar_panel(&mut self, ctx: &egui::Context, id: usize) {
        if let Some(indice) = self.pestanas.iter().position(|p| p.nodo.hojas() == [id]) {
            self.recordar_cerrada(indice);
        }
        self.quitar_panel(ctx, id);
    }

    /// Anota la pestaña que se va a cerrar, para poder reabrirla.
    fn recordar_cerrada(&mut self, indice: usize) {
        if let Some(guardada) = self.guardar_pestana(&self.pestanas[indice]) {
            self.sumar_cerradas(vec![(Instant::now(), guardada)]);
        }
    }

    /// Agrega pestañas para reabrir, también las de otra ventana. Quedan las últimas.
    fn sumar_cerradas(&mut self, otras: Vec<(Instant, PestanaGuardada)>) {
        const MAX_CERRADAS: usize = 10;
        self.cerradas.extend(otras);
        self.cerradas.sort_by_key(|(cuando, _)| *cuando);
        let sobran = self.cerradas.len().saturating_sub(MAX_CERRADAS);
        self.cerradas.drain(..sobran);
    }

    fn quitar_panel(&mut self, ctx: &egui::Context, id: usize) {
        let Some(indice) = self
            .pestanas
            .iter()
            .position(|p| p.nodo.hojas().contains(&id))
        else {
            return;
        };
        if id == SIN_PANEL {
            self.terminar_ajustes(ctx);
        }
        if let Some(mut panel) = self.paneles.remove(&id) {
            match panel.dejar_de_guardar() {
                Ok(Some(ruta)) => {
                    self.mostrar_nota(ctx, &format!("Salida guardada en {}", ruta.display()));
                }
                Ok(None) => {}
                Err(error) => self.aviso = Some(error),
            }
        }
        avisos::terminal_cerrada(id);
        let origen = self.visores.remove(&id).and_then(|v| v.origen);
        let pestana = &mut self.pestanas[indice];
        let nodo = std::mem::replace(&mut pestana.nodo, Nodo::Hoja(usize::MAX));
        match nodo.quitar(id) {
            Some(resto) => {
                pestana.ampliado = None;
                if pestana.enfocado == id {
                    let hojas = resto.hojas();
                    pestana.enfocado = origen.filter(|o| hojas.contains(o)).unwrap_or(hojas[0]);
                }
                pestana.nodo = resto;
            }
            None => {
                self.pestanas.remove(indice);
                if self.activa > indice || self.activa >= self.pestanas.len() {
                    self.activa = self.activa.saturating_sub(1);
                }
            }
        }
    }

    /// Alguno de los paneles tiene algo que perder: salida reciente, pantalla completa, SSH o un
    /// programa en marcha dentro del shell (por ejemplo `claude` esperando en su prompt).
    /// Deja en `en_uso` esos programas, por pestaña.
    fn hay_algo_en_uso(&mut self, ids: &[usize]) -> bool {
        let paneles = ids.iter().filter_map(|id| self.paneles.get(id));
        // Los cambios sin guardar se preguntan siempre: no hay cómo recuperarlos.
        let preguntar = self.configuracion.confirmar_cierre;
        let paneles = paneles.filter(|_| preguntar);
        let pids: Vec<u32> = paneles.filter_map(|p| p.pid()).collect();
        let hijos = crate::pty::programas_hijos(&pids);
        let mut en_uso = Vec::new();
        for pestana in &self.pestanas {
            let mut ocupada = false;
            let mut programas = Vec::new();
            let mut sin_guardar = Vec::new();
            for id in pestana.nodo.hojas() {
                if !ids.contains(&id) {
                    continue;
                }
                if let Some(visor) = self.visores.get(&id).filter(|v| v.sin_guardar()) {
                    sin_guardar.push(visor.nombre());
                }
                let Some(panel) = self.paneles.get(&id).filter(|_| preguntar) else {
                    continue;
                };
                let suyos = panel.pid().and_then(|pid| hijos.get(&pid));
                let suyos = suyos.map(Vec::as_slice).unwrap_or_default();
                let sin_aviso = &self.configuracion.cerrar_sin_preguntar;
                let mut importan = suyos
                    .iter()
                    .filter(|p| !esta_en_lista(sin_aviso, p))
                    .peekable();
                // Si solo corre lo que el usuario apuntó, lo que esté escribiendo tampoco importa.
                let solo_apuntados = !suyos.is_empty() && importan.peek().is_none();
                ocupada |= panel.ocupado() && (!solo_apuntados || panel.perfil.es_remoto());
                programas.extend(importan.cloned());
                // Un agente puede correr dentro de un programa apuntado, como `node`.
                if solo_apuntados
                    && let Some(agente) = &panel.agente
                    && !agentes::programas_de(agente.nombre).any(|p| esta_en_lista(sin_aviso, p))
                {
                    programas.push(agente.nombre.to_owned());
                }
            }
            programas.sort();
            programas.dedup();
            if ocupada || !programas.is_empty() || !sin_guardar.is_empty() {
                en_uso.push(EnUso {
                    pestana: self.titulo_de(pestana),
                    programas,
                    sin_guardar,
                });
            }
        }
        self.en_uso = en_uso;
        !self.en_uso.is_empty()
    }

    /// Las terminales de la ventana y los archivos con cambios.
    fn todos_los_paneles(&self) -> Vec<usize> {
        let visores = self.visores.iter().filter(|(_, v)| v.sin_guardar());
        let terminales = self.paneles.keys();
        terminales
            .chain(visores.map(|(id, _)| id))
            .copied()
            .collect()
    }

    /// Lo que se detendría al cerrar esta ventana, una línea por pestaña. Vacío si no hay nada o si
    /// el usuario eligió que no se le pregunte.
    fn en_marcha(&mut self) -> Vec<String> {
        let todos = self.todos_los_paneles();
        if !self.hay_algo_en_uso(&todos) {
            return Vec::new();
        }
        // Si hay otra pregunta abierta, `en_uso` debe volver a ser lo suyo.
        self.confirmacion_oculta |= self.confirmacion.is_some();
        let linea = |uso: &EnUso| format!("{}: {}", uso.pestana, uso.que());
        self.en_uso.iter().map(linea).collect()
    }

    /// Cierra el panel, o pide confirmación si tiene algo en uso.
    fn solicitar_cerrar_panel(&mut self, ctx: &egui::Context, id: usize) {
        if self.hay_algo_en_uso(&[id]) {
            self.confirmacion = Some(Confirmacion::Panel(id));
        } else {
            self.cerrar_panel(ctx, id);
        }
    }

    fn solicitar_cerrar_pestana(&mut self, ctx: &egui::Context, indice: usize) {
        let ids = self.pestanas[indice].nodo.hojas();
        if self.hay_algo_en_uso(&ids) {
            self.confirmacion = Some(Confirmacion::Pestana(self.pestanas[indice].id));
            // La pregunta sale en su pestaña.
            self.activa = indice;
        } else {
            // Si hay otra pregunta abierta, `en_uso` debe volver a ser lo suyo.
            self.confirmacion_oculta |= self.confirmacion.is_some();
            self.cerrar_pestana(ctx, indice);
        }
    }

    /// Intercepta el cierre de la ventana si hay varios paneles o alguno está en uso.
    fn vigilar_cierre_de_ventana(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.cerrada {
            return;
        }
        let todos = self.todos_los_paneles();
        // Se consulta siempre: también llena la lista de programas que muestra el aviso.
        let ocupado = self.hay_algo_en_uso(&todos);
        if ocupado || (self.configuracion.confirmar_cierre && self.paneles.len() > 1) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirmacion = Some(Confirmacion::Ventana);
        } else {
            self.cerrada = true;
        }
    }

    /// La confirmación pendiente se ve: es de toda la ventana o de la pestaña activa.
    fn hay_confirmacion_a_la_vista(&self) -> bool {
        let Some(activa) = self.pestanas.get(self.activa) else {
            return false;
        };
        match self.confirmacion {
            None => false,
            Some(Confirmacion::Ventana | Confirmacion::Demas(_)) => true,
            Some(Confirmacion::Pestana(id)) => activa.id == id,
            Some(Confirmacion::Panel(id)) => activa.nodo.hojas().contains(&id),
        }
    }

    /// Diálogo «¿Cerrar?»; Intro confirma y Escape cancela. El de una pestaña solo sale en ella.
    fn mostrar_confirmacion(&mut self, ctx: &egui::Context, zonas: Zonas) {
        /// Pestañas que se nombran al cerrar la ventana.
        const MAX_PESTANAS: usize = 6;
        let Some(que) = self.confirmacion else {
            return;
        };
        // Lo que se iba a cerrar pudo terminar solo mientras el aviso estaba abierto.
        let ids: Vec<usize> = match que {
            Confirmacion::Ventana => self.todos_los_paneles(),
            Confirmacion::Pestana(id) => self
                .posicion_de(id)
                .map(|n| self.pestanas[n].nodo.hojas())
                .unwrap_or_default(),
            // Sin la que iba a quedar, se cerrarían todas.
            Confirmacion::Demas(queda) if self.posicion_de(queda).is_none() => Vec::new(),
            Confirmacion::Demas(queda) => self.paneles_de_las_demas(queda),
            Confirmacion::Panel(id) if self.todos_los_paneles().contains(&id) => vec![id],
            Confirmacion::Panel(_) => Vec::new(),
        };
        if ids.is_empty() {
            self.confirmacion = None;
            return;
        }
        if !self.hay_confirmacion_a_la_vista() {
            self.confirmacion_oculta = true;
            return;
        }
        if std::mem::take(&mut self.confirmacion_oculta) {
            // Al volver a la pestaña, lo que estaba en marcha pudo cambiar.
            self.hay_algo_en_uso(&ids);
        }
        let titulo = match que {
            Confirmacion::Ventana if self.hay_otras => "¿Cerrar esta ventana?".to_owned(),
            Confirmacion::Ventana => "¿Cerrar Krust?".to_owned(),
            Confirmacion::Demas(_) => "¿Cerrar las demás pestañas?".to_owned(),
            Confirmacion::Pestana(_) => {
                format!("¿Cerrar «{}»?", self.titulo_de(&self.pestanas[self.activa]))
            }
            Confirmacion::Panel(id) => {
                let terminal = self.paneles.get(&id).map(titulo_panel);
                let archivo = || self.visores.get(&id).map(Visor::nombre);
                let nombre = terminal.or_else(archivo).unwrap_or_default();
                format!("¿Cerrar el panel «{nombre}»?")
            }
        };
        let mut lineas = Vec::new();
        let de_varias = matches!(que, Confirmacion::Ventana | Confirmacion::Demas(_));
        if de_varias {
            let terminales = ids.iter().filter(|id| self.paneles.contains_key(id));
            let terminales = terminales.count();
            if terminales > 1 {
                lineas.push(format!("Se cerrarán {terminales} terminales."));
            }
            for uso in self.en_uso.iter().take(MAX_PESTANAS) {
                lineas.push(format!("{}: {}", uso.pestana, uso.que()));
            }
            if self.en_uso.len() > MAX_PESTANAS {
                lineas.push(format!("Y {} más.", self.en_uso.len() - MAX_PESTANAS));
            }
        } else if let Some(uso) = self.en_uso.first() {
            if !uso.sin_guardar.is_empty() {
                let archivos = uso.sin_guardar.join(", ");
                lineas.push(format!(
                    "Se perderán los cambios sin guardar de {archivos}."
                ));
            }
            if !uso.programas.is_empty() {
                lineas.push(format!("En marcha: {}", uso.programas.join(", ")));
            } else if uso.sin_guardar.is_empty() {
                lineas.push("Tiene algo en uso.".to_owned());
            }
        }
        let dialogo = Dialogo {
            titulo: &titulo,
            clave: "cerrar",
            aceptar: "Cerrar",
            peligro: true,
            ..Dialogo::default()
        };
        let zona = if de_varias {
            zonas.ventana
        } else {
            zonas.pestana
        };
        let decision = dialogo.mostrar(ctx, zona, |ui| {
            for linea in lineas {
                ui.label(linea);
            }
        });
        let Some(aceptado) = decision else {
            return;
        };
        self.confirmacion = None;
        if !aceptado {
            return;
        }
        match que {
            Confirmacion::Ventana => self.cerrada = true,
            Confirmacion::Demas(queda) => self.cerrar_las_demas(ctx, queda),
            Confirmacion::Pestana(id) => {
                if let Some(indice) = self.posicion_de(id) {
                    self.cerrar_pestana(ctx, indice);
                }
            }
            Confirmacion::Panel(id) => self.cerrar_panel(ctx, id),
        }
    }

    fn cerrar_pestana(&mut self, ctx: &egui::Context, indice: usize) {
        self.recordar_cerrada(indice);
        for id in self.pestanas[indice].nodo.hojas() {
            self.quitar_panel(ctx, id);
        }
    }

    /// Cierra todas las pestañas menos `queda`, que se identifica con su `id`.
    fn cerrar_las_demas(&mut self, ctx: &egui::Context, queda: usize) {
        let otras: Vec<usize> = self.pestanas.iter().map(|p| p.id).collect();
        for id in otras.into_iter().filter(|id| *id != queda) {
            if let Some(indice) = self.posicion_de(id) {
                self.cerrar_pestana(ctx, indice);
            }
        }
        self.activa = self.posicion_de(queda).unwrap_or(0);
    }

    /// Terminales de todas las pestañas menos la que tiene ese `id`.
    fn paneles_de_las_demas(&self, queda: usize) -> Vec<usize> {
        let otras = self.pestanas.iter().filter(|p| p.id != queda);
        let mut ids: Vec<usize> = otras.flat_map(|p| p.nodo.hojas()).collect();
        let importan = self.todos_los_paneles();
        ids.retain(|id| importan.contains(id));
        ids
    }

    fn solicitar_cerrar_las_demas(&mut self, ctx: &egui::Context, queda: usize) {
        let ids = self.paneles_de_las_demas(queda);
        if self.hay_algo_en_uso(&ids) {
            self.confirmacion = Some(Confirmacion::Demas(queda));
        } else {
            self.confirmacion_oculta |= self.confirmacion.is_some();
            self.cerrar_las_demas(ctx, queda);
        }
    }

    /// Las terminales de la pestaña activa que se ven ahora.
    fn terminales_a_la_vista(&self) -> Vec<usize> {
        let pestana = &self.pestanas[self.activa];
        let mut hojas = match pestana.ampliado {
            Some(ampliado) => vec![ampliado],
            None => pestana.nodo.hojas(),
        };
        hojas.retain(|id| self.paneles.contains_key(id));
        hojas
    }

    /// Repite en las demás terminales a la vista lo que recibió la que tiene el foco.
    fn escribir_en_los_demas(&mut self, ctx: &egui::Context, enfocado: usize) {
        let replica = self
            .paneles
            .get_mut(&enfocado)
            .and_then(|p| p.replica.take());
        if !self.pestanas[self.activa].en_todos {
            return;
        }
        let terminales = self.terminales_a_la_vista();
        if self.pestanas[self.activa].ampliado.is_none() && terminales.len() < 2 {
            // Que no vuelva solo al dividir otra vez.
            self.pestanas[self.activa].en_todos = false;
        }
        let Some(replica) = replica else { return };
        for id in terminales.into_iter().filter(|id| *id != enfocado) {
            if let Some(panel) = self.paneles.get_mut(&id) {
                panel.replicar(ctx, &replica);
            }
        }
    }

    fn aplicar(&mut self, ctx: &egui::Context, orden: Orden) {
        if self.pestanas.is_empty() {
            return;
        }
        match orden {
            Orden::NuevaPestana => self.nueva_pestana(ctx),
            Orden::PestanaConPerfil(n) => {
                if let Some(perfil) = self.configuracion.perfiles_disponibles().get(n).cloned() {
                    self.nueva_pestana_con(ctx, perfil);
                }
            }
            Orden::Buscar => {
                let id = self.pestanas[self.activa].enfocado;
                if let Some(visor) = self.visores.get_mut(&id) {
                    visor.buscar();
                } else if let Some(panel) = self.paneles.get_mut(&id) {
                    match &mut panel.busqueda {
                        Some(b) => b.enfocar(),
                        None => panel.busqueda = Some(busqueda::Busqueda::nueva()),
                    }
                }
            }
            Orden::Ajustes => self.abrir_ajustes(),
            Orden::Avisos => {
                self.abrir_especial(Especial::Avisos);
            }
            Orden::Ssh => {
                self.abrir_especial(Especial::Ssh);
            }
            Orden::Administrador => self.abrir_como_administrador(ctx, None),
            Orden::Monitor => {
                self.abrir_especial(Especial::Monitor);
            }
            Orden::Puertos => {
                self.monitor.ver_puertos();
                self.abrir_especial(Especial::Monitor);
            }
            Orden::Lateral => self.lateral.visible = !self.lateral.visible,
            Orden::TecladoEnLateral => {
                self.lateral.visible = true;
                self.lateral.tomar_teclado = true;
                self.teclado_en_lateral = true;
            }
            Orden::Paleta => {
                self.leer_proyectos();
                self.leer_guardados();
                self.paleta_comandos = Some(comandos::Paleta::nueva());
            }
            Orden::Ampliar => {
                let pestana = &mut self.pestanas[self.activa];
                pestana.ampliado = match pestana.ampliado {
                    Some(_) => None,
                    None if pestana.nodo.hojas().len() > 1 && !pestana.especial.is_some() => {
                        Some(pestana.enfocado)
                    }
                    None => None,
                };
            }
            Orden::EscribirEnTodos => {
                let indice = self.activa;
                if self.terminales_a_la_vista().len() > 1 {
                    self.pestanas[indice].en_todos = !self.pestanas[indice].en_todos;
                } else {
                    self.pestanas[indice].en_todos = false;
                    self.mostrar_nota(ctx, "Hacen falta dos terminales a la vista en la pestaña.");
                }
            }
            Orden::ComandosGuardados => {
                // Con el archivo dañado no se abre: al guardar se perderían los demás.
                if self.leer_guardados() {
                    let comandos = self.guardados.clone();
                    self.dialogo_guardados = Some(guardados::Dialogo::nuevo(comandos));
                }
            }
            Orden::GuardarSalida => {
                self.alternar_salida(ctx, self.pestanas[self.activa].enfocado);
            }
            Orden::Importar => {
                self.terminar_ajustes(ctx);
                self.dialogo_importar = Some(importar::Dialogo::nuevo(&self.configuracion));
            }
            Orden::Reabrir => self.reabrir_pestana(ctx),
            Orden::Renombrar => self.pedir_renombrar(self.activa),
            Orden::SiguienteAgente => {
                if !self.ir_al_siguiente_agente() {
                    self.mostrar_nota(ctx, "Ningún agente te espera.");
                }
            }
            Orden::Separar => {
                let pestana = &self.pestanas[self.activa];
                let aviso = if pestana.especial.is_some() {
                    Some("Esta pestaña no se puede separar.")
                } else if self.pestanas.len() == 1 {
                    Some("Es la única pestaña de esta ventana.")
                } else {
                    None
                };
                match aviso {
                    Some(texto) => self.mostrar_nota(ctx, texto),
                    None => {
                        self.mudanza = Some(Mudanza {
                            pestana: pestana.id,
                            lugar: None,
                        });
                    }
                }
            }
            Orden::Marca(paso) => {
                let id = self.pestanas[self.activa].enfocado;
                if let Some(panel) = self.paneles.get_mut(&id) {
                    panel.grilla.saltar_marca(paso > 0);
                }
            }
            Orden::CopiarSalida => {
                let id = self.pestanas[self.activa].enfocado;
                if let Some(panel) = self.paneles.get_mut(&id)
                    && panel.grilla.seleccionar_ultima_salida()
                    && let Some(texto) = panel.grilla.texto_seleccionado()
                {
                    ctx.copy_text(texto);
                }
            }
            Orden::PlegarSalida => {
                let id = self.pestanas[self.activa].enfocado;
                if let Some(panel) = self.paneles.get_mut(&id)
                    && !panel.grilla.alternar_ultimo_pliegue()
                {
                    self.mostrar_nota(ctx, "No hay ninguna salida que plegar.");
                }
            }
            Orden::Zoom(paso) => {
                let actual = self.configuracion.tamano_fuente;
                self.configuracion.tamano_fuente = if paso == 0 {
                    Configuracion::default().tamano_fuente
                } else {
                    (actual + f32::from(paso)).clamp(8.0, 48.0)
                };
            }
            Orden::Dividir(eje) => self.dividir(ctx, eje),
            Orden::CerrarPanel => {
                let id = self.pestanas[self.activa].enfocado;
                self.solicitar_cerrar_panel(ctx, id);
            }
            Orden::MoverPestana(paso) => self.mover_pestana(self.activa, paso),
            Orden::PestanaSiguiente => self.activa = (self.activa + 1) % self.pestanas.len(),
            Orden::PestanaAnterior => {
                self.activa = (self.activa + self.pestanas.len() - 1) % self.pestanas.len();
            }
            Orden::Foco(direccion) => {
                let pestana = &self.pestanas[self.activa];
                // El área no importa: solo cuentan las posiciones relativas.
                let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 1000.0));
                let (rects, _) = pestana.nodo.repartir(area);
                if let Some(vecino) = disposicion::vecino(&rects, pestana.enfocado, direccion) {
                    self.pestanas[self.activa].enfocado = vecino;
                    self.pestanas[self.activa].ampliado = None;
                }
            }
        }
    }

    /// Pone un campo de texto en lugar del título de la pestaña `indice`.
    fn pedir_renombrar(&mut self, indice: usize) {
        let Some(pestana) = self.pestanas.get(indice) else {
            return;
        };
        if pestana.especial.is_some() {
            return;
        }
        self.renombrando = Some(Renombrado {
            pestana: pestana.id,
            texto: self.titulo_de(pestana),
            inicial: self.titulo_de(pestana),
            nuevo: true,
        });
        self.activa = indice;
    }

    /// Entradas de la paleta de comandos: las órdenes con su atajo, un perfil por entrada y el
    /// archivo de configuración.
    fn entradas_de_paleta(&self) -> Vec<comandos::Entrada> {
        let mut entradas: Vec<comandos::Entrada> = atajos::comandos(&self.configuracion.atajos)
            .into_iter()
            .map(|(orden, etiqueta, atajo)| comandos::Entrada {
                etiqueta: etiqueta.to_owned(),
                claves: "".into(),
                atajo,
                accion: comandos::Accion::Orden(orden),
            })
            .collect();
        for guardado in &self.guardados {
            let mut comando: String = guardados::resumen(&guardado.comando);
            if comando.chars().count() > 32 {
                comando = comando.chars().take(31).chain(['…']).collect();
            }
            entradas.push(comandos::Entrada {
                etiqueta: format!("Comando: {}", guardado.nombre),
                claves: guardado.comando.clone().into(),
                atajo: comando,
                accion: comandos::Accion::UsarGuardado(guardado.nombre.clone()),
            });
        }
        for (n, perfil) in self.configuracion.perfiles_disponibles().iter().enumerate() {
            entradas.push(comandos::Entrada {
                etiqueta: format!("Nueva pestaña con {}", perfil.nombre),
                claves: "".into(),
                atajo: String::new(),
                accion: comandos::Accion::NuevaPestanaCon(n),
            });
        }
        let mut agregar = |etiqueta: String, accion| {
            entradas.push(comandos::Entrada {
                etiqueta,
                claves: "".into(),
                atajo: String::new(),
                accion,
            });
        };
        for Proyecto { nombre, .. } in &self.proyectos {
            agregar(
                format!("Abrir el proyecto {nombre}"),
                comandos::Accion::AbrirProyecto(nombre.clone()),
            );
        }
        if !self.pestanas[self.activa].especial.is_some() {
            agregar(
                "Guardar la pestaña como proyecto".to_owned(),
                comandos::Accion::GuardarProyecto,
            );
        }
        for Proyecto { nombre, .. } in &self.proyectos {
            agregar(
                format!("Quitar el proyecto {nombre}"),
                comandos::Accion::QuitarProyecto(nombre.clone()),
            );
        }
        entradas.push(comandos::Entrada {
            etiqueta: "Abrir el archivo de configuración (config.toml)".to_owned(),
            claves: "".into(),
            atajo: String::new(),
            accion: comandos::Accion::AbrirConfiguracion,
        });
        for (i, pestana) in self.pestanas.iter().enumerate() {
            if i != self.activa {
                entradas.push(comandos::Entrada {
                    etiqueta: format!("Ir a la pestaña {}", self.titulo_de(pestana)),
                    claves: "abierta".into(),
                    atajo: String::new(),
                    accion: comandos::Accion::IrAPestana(pestana.id),
                });
            }
        }
        for opcion in buscar_ajuste::OPCIONES {
            entradas.push(comandos::Entrada {
                etiqueta: format!("Ajustes: {}", opcion.nombre),
                claves: opcion.claves.into(),
                atajo: opcion.seccion.nombre().to_owned(),
                accion: comandos::Accion::Ajuste(opcion),
            });
        }
        entradas
    }

    fn mostrar_paleta(&mut self, ctx: &egui::Context) {
        if self.paleta_comandos.is_none() {
            return;
        }
        let entradas = self.entradas_de_paleta();
        let Some(paleta) = &mut self.paleta_comandos else {
            return;
        };
        match paleta.mostrar(ctx, &entradas) {
            comandos::Resultado::Abierta => {}
            comandos::Resultado::Cerrar => self.paleta_comandos = None,
            comandos::Resultado::Ejecutar(accion) => {
                self.paleta_comandos = None;
                match accion {
                    comandos::Accion::Orden(orden) => self.aplicar(ctx, orden),
                    comandos::Accion::NuevaPestanaCon(n) => {
                        self.aplicar(ctx, Orden::PestanaConPerfil(n));
                    }
                    comandos::Accion::IrAPestana(id) => {
                        if let Some(indice) = self.posicion_de(id) {
                            self.activa = indice;
                        }
                    }
                    comandos::Accion::Ajuste(opcion) => {
                        self.abrir_ajustes();
                        self.ajustes.ver_opcion(ctx, opcion);
                    }
                    comandos::Accion::UsarGuardado(nombre) => {
                        let guardado = self.guardados.iter().find(|g| g.nombre == nombre);
                        if let Some(guardado) = guardado.cloned() {
                            self.usar_guardado(ctx, &guardado);
                        }
                    }
                    comandos::Accion::GuardarProyecto => self.pedir_guardar_proyecto(ctx),
                    comandos::Accion::AbrirProyecto(nombre) => self.abrir_proyecto(ctx, &nombre),
                    comandos::Accion::QuitarProyecto(nombre) => {
                        self.dialogo_proyecto = Some(proyectos::Dialogo::Quitar(nombre));
                    }
                    comandos::Accion::AbrirConfiguracion => {
                        if let Err(error) = Configuracion::abrir_en_editor() {
                            self.aviso = Some(error);
                        }
                    }
                }
            }
        }
    }

    fn leer_proyectos(&mut self) {
        match crate::proyectos::leer() {
            Ok(proyectos) => self.proyectos = proyectos,
            Err(error) => {
                self.proyectos.clear();
                self.aviso = Some(error);
            }
        }
    }

    /// `false` si no se pudieron leer.
    fn leer_guardados(&mut self) -> bool {
        match crate::guardados::leer() {
            Ok(guardados) => {
                self.guardados = guardados;
                true
            }
            Err(error) => {
                self.guardados.clear();
                self.aviso = Some(error);
                false
            }
        }
    }

    /// Escribe un comando guardado en la terminal con el foco, o en todas si así se escribe.
    fn usar_guardado(&mut self, ctx: &egui::Context, guardado: &Guardado) {
        let pestana = &self.pestanas[self.activa];
        let destinos = if pestana.en_todos {
            self.terminales_a_la_vista()
        } else {
            vec![pestana.enfocado]
        };
        let mut hay_terminal = false;
        let mut escrito = false;
        for id in destinos {
            if let Some(panel) = self.paneles.get_mut(&id) {
                hay_terminal = true;
                escrito |= panel.escribir_comando(&guardado.comando, guardado.ejecutar);
            }
        }
        if !hay_terminal {
            self.mostrar_nota(ctx, "Pasa a una terminal para usar un comando guardado.");
        } else if !escrito {
            self.mostrar_nota(ctx, "No se escribió: esa terminal no está conectada.");
        }
    }

    fn mostrar_dialogo_guardados(&mut self, ctx: &egui::Context, zona: egui::Rect) {
        let Some(dialogo) = &mut self.dialogo_guardados else {
            return;
        };
        match dialogo.mostrar(ctx, zona) {
            guardados::Resultado::Abierto => return,
            guardados::Resultado::Cerrar => {}
            guardados::Resultado::Usar(guardado) => self.usar_guardado(ctx, &guardado),
            guardados::Resultado::Fallo(error) => self.aviso = Some(error),
        }
        self.dialogo_guardados = None;
    }

    fn mostrar_dialogo_importar(&mut self, ctx: &egui::Context, zona: egui::Rect) {
        let Some(dialogo) = &mut self.dialogo_importar else {
            return;
        };
        match dialogo.mostrar(ctx, zona, &self.configuracion) {
            importar::Resultado::Abierto => return,
            importar::Resultado::Cerrar => {}
            importar::Resultado::Importar(elegidas) => {
                let mut cuantas = 0;
                let guardado = self.cambiar_servidores(ctx, |c| {
                    cuantas = crate::configuracion::importar::agregar(c, elegidas);
                });
                if guardado {
                    let texto = match cuantas {
                        1 => "Se importó 1 conexión.".to_owned(),
                        n => format!("Se importaron {n} conexiones."),
                    };
                    self.mostrar_nota(ctx, &format!("{texto} Están en Perfiles."));
                }
            }
        }
        self.dialogo_importar = None;
    }

    /// Hay un diálogo que ocupa toda la ventana.
    fn hay_dialogo_de_ventana(&self) -> bool {
        self.dialogo_proyecto.is_some()
            || self.dialogo_guardados.is_some()
            || self.dialogo_importar.is_some()
    }

    /// Empieza a guardar en un archivo lo que sale en ese panel, o termina.
    fn alternar_salida(&mut self, ctx: &egui::Context, id: usize) {
        let de_este = |p: &&Pestana| p.nodo.hojas().contains(&id);
        let titulo = self.pestanas.iter().find(de_este);
        let titulo = titulo.map(|p| self.titulo_de(p)).unwrap_or_default();
        let Some(panel) = self.paneles.get_mut(&id) else {
            self.mostrar_nota(ctx, "Pasa a una terminal para guardar su salida.");
            return;
        };
        let resultado = if panel.archivo_de_salida().is_some() {
            panel
                .dejar_de_guardar()
                .map(|ruta| (ruta.unwrap_or_default(), "Salida guardada en"))
        } else {
            panel
                .guardar_salida(&self.configuracion.carpeta_salida, &titulo)
                .map(|ruta| (ruta, "Puede incluir datos privados. Se guarda en"))
        };
        match resultado {
            Ok((ruta, texto)) => self.mostrar_nota(ctx, &format!("{texto} {}", ruta.display())),
            Err(error) => self.aviso = Some(error),
        }
    }

    /// Abre el diálogo para guardar la pestaña activa como proyecto.
    fn pedir_guardar_proyecto(&mut self, ctx: &egui::Context) {
        self.leer_proyectos();
        let pestana = &self.pestanas[self.activa];
        let Some(contenido) = self.guardar_nodo(&pestana.nodo) else {
            self.mostrar_nota(ctx, "Esta pestaña no tiene terminales que guardar.");
            return;
        };
        let terminales: Vec<usize> = pestana
            .nodo
            .hojas()
            .into_iter()
            .filter(|id| self.paneles.contains_key(id))
            .collect();
        let paneles = terminales
            .iter()
            .filter_map(|id| self.paneles.get(id))
            .map(|panel| proyectos::PanelDeProyecto {
                descripcion: match panel.carpeta() {
                    Some(carpeta) => format!("{} · {carpeta}", panel.perfil.nombre),
                    None => panel.perfil.nombre.clone(),
                },
                admite_comando: !panel.perfil.es_remoto(),
                comando: String::new(),
            })
            .collect();
        let guardada = PestanaGuardada {
            nombre: None,
            enfocado: terminales
                .iter()
                .position(|id| *id == pestana.enfocado)
                .unwrap_or(0),
            contenido,
        };
        self.dialogo_proyecto = Some(proyectos::Dialogo::guardar(
            self.titulo_de(pestana),
            guardada,
            paneles,
            self.proyectos.clone(),
        ));
    }

    /// Abre el proyecto en una pestaña nueva y pone en marcha sus comandos.
    fn abrir_proyecto(&mut self, ctx: &egui::Context, nombre: &str) {
        let Some(proyecto) = self.proyectos.iter().find(|p| p.nombre == nombre).cloned() else {
            return;
        };
        let perfiles = self.configuracion.perfiles_conocidos();
        let nodo = self.recuperar_nodo(ctx, &proyecto.contenido, &perfiles);
        let hojas = nodo.hojas();
        let mut omitidos = 0;
        let comandos = proyecto.comandos.iter().map(|c| c.trim());
        for ((id, (perfil, carpeta)), comando) in
            hojas.iter().zip(proyecto.contenido.paneles()).zip(comandos)
        {
            let Some(panel) = self.paneles.get_mut(id) else {
                continue;
            };
            if comando.is_empty() || panel.perfil.es_remoto() {
                continue;
            }
            // En otra carpeta o con otro shell, el comando podría hacer algo distinto.
            let igual = panel.perfil.nombre == perfil
                && (carpeta.is_empty() || panel::es_carpeta_local(carpeta));
            if igual {
                panel.empezar_con(comando);
            } else {
                omitidos += 1;
            }
        }
        self.pestanas.push(Pestana {
            id: Self::nuevo_id(),
            enfocado: *hojas.get(proyecto.enfocado).unwrap_or(&hojas[0]),
            nodo,
            especial: None,
            ampliado: None,
            en_todos: false,
            nombre: Some(proyecto.nombre),
        });
        self.activa = self.pestanas.len() - 1;
        if omitidos > 0 {
            self.mostrar_nota(
                ctx,
                "Falta una carpeta o un perfil del proyecto: su comando no se ejecutó.",
            );
        }
    }

    /// Panel de la pestaña activa con un pegado o un envío por confirmar. Los de otras esperan a que se vean.
    fn panel_con_pregunta(&self) -> Option<usize> {
        let hojas = self.pestanas.get(self.activa)?.nodo.hojas();
        hojas.into_iter().find(|id| {
            let panel = self.paneles.get(id);
            panel.is_some_and(|p| {
                p.pegado_en_duda.is_some() || p.envio.as_ref().is_some_and(Envio::por_confirmar)
            })
        })
    }

    /// Pregunta antes de pegar algo que parece peligroso. Intro no lo pega sin elegir el botón.
    fn mostrar_pegado_en_duda(&mut self, ctx: &egui::Context, zona: egui::Rect) {
        let Some(id) = self.panel_con_pregunta() else {
            return;
        };
        let Some(panel) = self.paneles.get_mut(&id) else {
            return;
        };
        let Some(duda) = &panel.pegado_en_duda else {
            if let Some(envio) = &mut panel.envio
                && envio.preguntar(ctx, zona) == Some(false)
            {
                panel.envio = None;
            }
            return;
        };
        let titulo = format!("¿Pegar este comando en «{}»?", titulo_panel(panel));
        let dialogo = Dialogo {
            titulo: &titulo,
            clave: "pegar",
            aceptar: "Pegar",
            peligro: true,
            intro: false,
            ancho: 480.0,
            ..Dialogo::default()
        };
        let decision = dialogo.mostrar(ctx, zona, |ui| {
            let alto = (zona.height() - 180.0).clamp(60.0, 360.0);
            let lista = egui::ScrollArea::vertical().max_height(alto);
            lista.show(ui, |ui| {
                for hallazgo in &duda.hallazgos {
                    let icono = egui_phosphor::regular::WARNING;
                    let titulo = format!("{icono}  {}", hallazgo.tipo.titulo());
                    ui.colored_label(ui.visuals().warn_fg_color, titulo);
                    ui.label(hallazgo.tipo.motivo());
                    ui.monospace(&hallazgo.detalle);
                    ui.add_space(8.0);
                }
            });
            ui.weak(if duda.se_ejecuta {
                "Se ejecutará al pegarlo: lleva saltos de línea."
            } else {
                "No se ejecutará hasta que pulses Intro."
            });
        });
        if decision.is_none() {
            return;
        }
        if let Some(duda) = panel.pegado_en_duda.take()
            && decision == Some(true)
        {
            panel.pegar(&duda.texto);
            let pestana = &self.pestanas[self.activa];
            if pestana.en_todos && pestana.enfocado == id {
                for otro in self.terminales_a_la_vista() {
                    if otro != id
                        && let Some(panel) = self.paneles.get_mut(&otro)
                    {
                        panel.pegar(&duda.texto);
                    }
                }
            }
        }
    }

    fn mostrar_dialogo_proyecto(&mut self, ctx: &egui::Context, zona: egui::Rect) {
        let Some(dialogo) = &mut self.dialogo_proyecto else {
            return;
        };
        match dialogo.mostrar(ctx, zona) {
            proyectos::Resultado::Abierto => return,
            proyectos::Resultado::Cerrar => {}
            proyectos::Resultado::Hecho(texto) => self.mostrar_nota(ctx, &texto),
            proyectos::Resultado::Fallo(error) => self.aviso = Some(error),
        }
        self.dialogo_proyecto = None;
    }

    fn atender_servidor(
        &mut self,
        ctx: &egui::Context,
        orden: servidores::Orden,
        elegido: Option<Perfil>,
    ) {
        use servidores::{Dialogo, Orden};
        let nombre = elegido.as_ref().map_or("", |p| &p.nombre).to_owned();
        let nombre = nombre.as_str();
        let guardado = self.configuracion.servidores.iter();
        // Otro perfil puede llamarse igual que un servidor.
        let servidor = guardado
            .clone()
            .find(|s| s.nombre == nombre && elegido == Some(s.perfil()))
            .cloned();
        let mut grupos: Vec<String> = guardado.map(|s| s.grupo.clone()).collect();
        grupos.retain(|g| !g.is_empty());
        grupos.sort();
        grupos.dedup();
        if orden == Orden::Importar {
            self.aplicar(ctx, atajos::Orden::Importar);
            return;
        }
        let conocidos = self.configuracion.perfiles_conocidos();
        let mut ocupados: Vec<String> = conocidos.into_iter().map(|p| p.nombre).collect();
        let nueva = |conexion| Perfil {
            conexion,
            ..Perfil::default()
        };
        let conexion = match orden {
            Orden::Nuevo => {
                let servidor = Servidor {
                    mantener_viva: true,
                    ..Servidor::default()
                };
                self.abrir_dialogo_servidor(Dialogo::editar(None, servidor, ocupados, grupos));
                return;
            }
            Orden::NuevoTelnet => Some(nueva(Conexion::Telnet)),
            Orden::NuevoSerie => Some(nueva(Conexion::Serie)),
            Orden::Quitar => {
                if let Some(perfil) = elegido {
                    self.abrir_dialogo_servidor(Dialogo::quitar(perfil, servidor.is_some()));
                }
                return;
            }
            Orden::Convertir => {
                ocupados.retain(|n| n != nombre);
                if let Some(perfil) = elegido {
                    self.abrir_dialogo_servidor(Dialogo::convertir(perfil, ocupados, grupos));
                }
                return;
            }
            Orden::EnAjustes => {
                self.abrir_ajustes();
                self.ajustes.ver_perfil(nombre);
                return;
            }
            Orden::Ocultar => {
                let guardado = self.cambiar_servidores(ctx, |c| {
                    if !c.perfiles_ocultos.iter().any(|p| p == nombre) {
                        c.perfiles_ocultos.push(nombre.to_owned());
                    }
                });
                if guardado {
                    let texto =
                        format!("«{nombre}» oculto. Se vuelve a mostrar en Ajustes, Perfiles.");
                    self.mostrar_nota(ctx, &texto);
                }
                return;
            }
            Orden::Gestor => {
                self.abrir_especial(Especial::Ssh);
                return;
            }
            Orden::ConfigSsh => {
                if let Some(casa) = std::env::home_dir() {
                    let ruta = casa.join(".ssh").join("config");
                    // Sin extensión, Windows no sabe con qué abrirlo: el visor sí, y tiene «Abrir con».
                    if self.configuracion.editor.trim().is_empty() {
                        self.ver_archivo(ctx, ruta, None);
                    } else {
                        self.abrir_fuera(&Destino::Archivo {
                            ruta,
                            linea: None,
                            columna: None,
                        });
                    }
                }
                return;
            }
            _ => elegido.filter(|p| p.conexion != Conexion::Programa),
        };
        if let Some(mut perfil) = conexion {
            self.abrir_dialogo_servidor(match orden {
                Orden::Editar => {
                    ocupados.retain(|n| n != nombre);
                    Dialogo::conexion(Some(perfil.clone()), perfil, ocupados)
                }
                _ => {
                    if orden == Orden::Duplicar {
                        perfil.nombre = format!("{nombre} (copia)");
                    }
                    Dialogo::conexion(None, perfil, ocupados)
                }
            });
            return;
        }
        let Some(mut servidor) = servidor else {
            return;
        };
        match orden {
            Orden::Editar => {
                ocupados.retain(|n| n != nombre);
                let original = Some(nombre.to_owned());
                self.abrir_dialogo_servidor(Dialogo::editar(original, servidor, ocupados, grupos));
            }
            Orden::Duplicar => {
                servidor.nombre = format!("{nombre} (copia)");
                self.abrir_dialogo_servidor(Dialogo::editar(None, servidor, ocupados, grupos));
            }
            Orden::Probar => {
                self.abrir_dialogo_servidor(Dialogo::probar(ctx, servidor));
            }
            Orden::Instalar => self.instalar_llave(ctx, &servidor),
            Orden::Clave => {
                let perfil = Perfil {
                    nombre: "Clave de la llave".to_owned(),
                    programa: "ssh-keygen".to_owned(),
                    argumentos: vec!["-p".to_owned(), "-f".to_owned(), servidor.llave],
                    ..Perfil::default()
                };
                self.agregar_pestana(ctx, perfil, None);
                self.mostrar_nota(ctx, "Al terminar, la pestaña se cierra sola.");
            }
            // Ya se atendieron arriba.
            Orden::Nuevo
            | Orden::NuevoTelnet
            | Orden::NuevoSerie
            | Orden::Importar
            | Orden::Quitar
            | Orden::Convertir
            | Orden::EnAjustes
            | Orden::Ocultar
            | Orden::Gestor
            | Orden::ConfigSsh => {}
        }
    }

    fn instalar_llave(&mut self, ctx: &egui::Context, servidor: &Servidor) {
        match servidor.perfil_de_instalacion() {
            Ok(perfil) => {
                self.agregar_pestana(ctx, perfil, None);
                // Es una sesión del servidor: se cuenta al quitarlo.
                let nuevo = self.pestanas[self.activa].enfocado;
                if let Some(panel) = self.paneles.get(&nuevo) {
                    panel.contar_como(servidor.perfil());
                }
            }
            Err(error) => self.aviso = Some(error),
        }
    }

    fn abrir_dialogo_servidor(&mut self, dialogo: servidores::Dialogo) {
        if let Some(pestana) = self.pestanas.get(self.activa) {
            self.dialogos_servidor.insert(pestana.id, dialogo);
        }
    }

    /// La pestaña a la vista tiene abierto un diálogo de conexión.
    fn hay_dialogo_servidor(&self) -> bool {
        let activa = self.pestanas.get(self.activa);
        activa.is_some_and(|p| self.dialogos_servidor.contains_key(&p.id))
    }

    fn mostrar_dialogo_servidor(&mut self, ctx: &egui::Context, zona: egui::Rect) {
        let pestanas = &self.pestanas;
        self.dialogos_servidor
            .retain(|id, _| pestanas.iter().any(|p| p.id == *id));
        for dialogo in self.dialogos_servidor.values_mut() {
            if let Some((servidor, entra)) = dialogo.recoger_prueba() {
                llaves::Pruebas::anotar(&servidor, entra, &self.configuracion.servidores);
                self.gestor_ssh.actualizar(ctx);
            }
        }
        // Guardar puede abrir otra pestaña: se cierra el de esta.
        let Some(pestana) = pestanas.get(self.activa).map(|p| p.id) else {
            return;
        };
        let Some(dialogo) = self.dialogos_servidor.get_mut(&pestana) else {
            return;
        };
        match dialogo.mostrar(ctx, zona) {
            servidores::Resultado::Abierto => return,
            servidores::Resultado::Cerrar => {}
            servidores::Resultado::Guardar {
                original,
                servidor,
                instalar,
                reemplaza,
            } => {
                let nuevo = servidor.clone();
                let guardado = self.cambiar_servidores(ctx, |c| {
                    let anterior = original.as_deref().unwrap_or_default();
                    if original.is_some() && c.perfil_predeterminado == anterior {
                        c.perfil_predeterminado.clone_from(&nuevo.nombre);
                    }
                    let lugar = c.servidores.iter().position(|s| s.nombre == anterior);
                    if let Some(perfil) = &reemplaza {
                        c.perfiles.retain(|p| p != perfil);
                        if c.perfil_predeterminado == perfil.nombre {
                            c.perfil_predeterminado.clone_from(&nuevo.nombre);
                        }
                    }
                    match lugar.filter(|_| original.is_some()) {
                        Some(lugar) => c.servidores[lugar] = nuevo,
                        None => c.servidores.push(nuevo),
                    }
                });
                if guardado && instalar {
                    self.instalar_llave(ctx, &servidor);
                }
            }
            servidores::Resultado::GuardarConexion {
                original,
                perfil,
                clave,
            } => {
                let nueva = perfil.clone();
                let anterior = original.clone();
                let guardado = self.cambiar_servidores(ctx, |c| {
                    let lugar = original
                        .as_ref()
                        .and_then(|o| c.perfiles.iter().position(|p| p == o));
                    if let Some(o) = &original
                        && !o.nombre.is_empty()
                        && c.perfil_predeterminado == o.nombre
                    {
                        c.perfil_predeterminado.clone_from(&perfil.nombre);
                    }
                    match lugar {
                        Some(lugar) => c.perfiles[lugar] = perfil,
                        None => c.perfiles.push(perfil),
                    }
                });
                if guardado && nueva.conexion == Conexion::Telnet {
                    self.guardar_clave(anterior.as_ref(), &nueva, clave);
                }
            }
            servidores::Resultado::Quitar(que) => {
                let perfil = &que.perfil;
                let abiertas = panel::sesiones_de(perfil);
                let guardado = self.cambiar_servidores(ctx, |c| {
                    if que.es_servidor {
                        c.servidores.retain(|s| s.nombre != perfil.nombre);
                    } else if let Some(lugar) = c.perfiles.iter().position(|p| p == perfil) {
                        c.perfiles.remove(lugar);
                    }
                });
                if guardado {
                    self.olvidar_clave(perfil);
                }
                if guardado && que.cerrar_sesiones {
                    panel::pedir_cierre_de(perfil);
                    let ventanas: Vec<_> = ctx.input(|i| i.raw.viewports.keys().copied().collect());
                    for ventana in ventanas {
                        ctx.request_repaint_of(ventana);
                    }
                } else if guardado && abiertas > 0 {
                    let texto =
                        format!("«{}» quitado. {}", perfil.nombre, siguen_abiertas(abiertas));
                    self.mostrar_nota(ctx, &texto);
                }
            }
        }
        self.dialogos_servidor.remove(&pestana);
    }

    fn guardar_clave(
        &mut self,
        anterior: Option<&Perfil>,
        perfil: &Perfil,
        que: servidores::Clave,
    ) {
        use servidores::Clave;
        let nombre = perfil.nombre_de_clave();
        let cambia = anterior.filter(|p| p.nombre_de_clave() != nombre);
        let clave = match que {
            Clave::Nueva(clave) => Some(clave),
            // Se corrigió el usuario o el servidor: su contraseña va con él.
            Clave::Conservar => cambia.and_then(|p| clave::leer(&p.nombre_de_clave())),
            Clave::Olvidar => {
                clave::quitar(&nombre);
                None
            }
        };
        if let Some(clave) = clave
            && let Err(error) = clave::guardar(&nombre, &perfil.usuario, &clave)
        {
            self.aviso = Some(error);
            return;
        }
        if let Some(anterior) = cambia {
            self.olvidar_clave(anterior);
        }
    }

    /// Borra la contraseña de una conexión que ya no está, salvo que otra igual la use.
    fn olvidar_clave(&self, perfil: &Perfil) {
        let nombre = perfil.nombre_de_clave();
        let mut perfiles = self.configuracion.perfiles.iter();
        let es_telnet = |p: &Perfil| p.conexion == Conexion::Telnet;
        if es_telnet(perfil) && !perfiles.any(|p| es_telnet(p) && p.nombre_de_clave() == nombre) {
            clave::quitar(&nombre);
        }
    }

    /// Cambia los servidores y guarda. `false` si no se pudo.
    fn cambiar_servidores(
        &mut self,
        ctx: &egui::Context,
        cambio: impl FnOnce(&mut Configuracion),
    ) -> bool {
        // Lo que Ajustes tenga a medias va antes: si no, al guardarse borraría este cambio.
        self.terminar_ajustes(ctx);
        let mut nueva = self.configuracion.clone();
        cambio(&mut nueva);
        match nueva.guardar() {
            Ok(()) => {
                self.aplicar_configuracion(ctx, nueva);
                true
            }
            Err(error) => {
                self.aviso = Some(error);
                false
            }
        }
    }

    /// Cambia de lugar la pestaña `indice` (-1 a la izquierda, 1 a la derecha); la activa la sigue.
    fn mover_pestana(&mut self, indice: usize, paso: i8) {
        let destino = indice as isize + isize::from(paso);
        if destino < 0 || destino as usize >= self.pestanas.len() {
            return;
        }
        let destino = destino as usize;
        self.pestanas.swap(indice, destino);
        if self.activa == indice {
            self.activa = destino;
        } else if self.activa == destino {
            self.activa = indice;
        }
    }

    /// Marca qué paneles trabajaron, terminaron o sonaron la campana sin que se vieran, y pide
    /// atención a la ventana (parpadeo en la barra de tareas) cuando no está en primer plano.
    fn revisar_avisos(&mut self, ctx: &egui::Context, ventana: egui::ViewportId) {
        let (ventana_activa, krust_detras) = ctx.input(|i| {
            let ventanas = &i.raw.viewports;
            let propia = ventanas.get(&ventana);
            (
                propia.is_none_or(|v| v.focused.unwrap_or(true) && v.visible() != Some(false)),
                // Con otra ventana de Krust delante basta con las señales de la bandeja.
                // Una ventana minimizada puede conservar el foco.
                !ventanas
                    .values()
                    .any(|v| v.focused.unwrap_or(false) && v.visible() != Some(false)),
            )
        });
        let a_la_vista = if ventana_activa {
            let activa = &self.pestanas[self.activa];
            // Con uno ampliado, los demás no se ven.
            activa
                .ampliado
                .map_or_else(|| activa.nodo.hojas(), |a| vec![a])
        } else {
            Vec::new()
        };
        let mut pendiente = None;
        let mut avisar = false;
        let mut nota = None;
        let notificar = self.configuracion.avisos && krust_detras;
        let largo = self.configuracion.aviso_de_comando;
        for (id, panel) in &mut self.paneles {
            let visto = a_la_vista.contains(id);
            let cambio = panel.actualizar_aviso(visto, &mut pendiente);
            avisar |= cambio;
            let mensaje = panel.tomar_mensaje(visto);
            let terminado = panel.grilla.terminado.take();
            if let Some((_, codigo)) = terminado {
                if self.pide_administrador == Some(*id) {
                    self.pide_administrador = None;
                }
                let fallo = codigo.is_some_and(|c| c != 0);
                if fallo
                    && administrador::se_ofrece()
                    && !panel.perfil.es_remoto()
                    && let Some(salida) = panel.grilla.texto_de_la_ultima_salida()
                    && administrador::lo_pide(&salida)
                {
                    self.pide_administrador = Some(*id);
                }
            }
            let terminado = terminado.filter(|(duracion, _)| {
                !visto && largo > 0 && duracion.as_secs() >= u64::from(largo)
            });
            let agente = if cambio {
                panel.agente_a_avisar()
            } else {
                panel.agente.as_ref().map(|a| a.nombre)
            };
            let nombre = titulo_panel(panel);
            let (titulo, texto) = if let Some(mensaje) = mensaje {
                // El título lo pone Krust: el mensaje es de un programa y podría engañar.
                let titulo = agente.unwrap_or("Terminal").to_owned();
                let texto = format!("{nombre}: {mensaje}");
                if !krust_detras {
                    nota = Some(texto.clone());
                }
                (titulo, texto)
            } else if let Some(agente) = agente
                && cambio
            {
                let que = if panel.agente.is_some() && panel.pide_permiso() {
                    "pide permiso"
                } else {
                    "terminó"
                };
                (format!("{agente} {que}"), nombre)
            } else if let Some((duracion, codigo)) = terminado {
                let titulo = match codigo {
                    None | Some(0) => "Comando terminado",
                    Some(_) => "Comando con error",
                };
                let duracion = bloques::texto_de_duracion(duracion);
                (titulo.to_owned(), format!("{nombre}: tardó {duracion}"))
            } else {
                continue;
            };
            avisos::anotar(&titulo, &texto, *id, &titulo_panel(panel), None);
            if notificar {
                avisos::mostrar(ctx, &titulo, &texto, *id);
            }
        }
        let quitar = self.configuracion.quitar_avisos == QuitarAvisos::AlAbrirlos;
        avisos::marcar_vistos(&a_la_vista, quitar);
        if let Some(respuesta) = self.elevando.as_mut().and_then(Consulta::tomar) {
            self.elevando = None;
            nota = respuesta.or(nota);
        }
        if let Some(nota) = nota {
            self.mostrar_nota(ctx, &nota);
        }
        if avisar && !ventana_activa {
            ctx.send_viewport_cmd_to(
                ventana,
                egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational),
            );
        }
        if let Some(falta) = pendiente {
            ctx.request_repaint_after(falta);
        }
    }

    /// Perfiles para mostrar en cada cuadro, sin consultarlos cada vez.
    fn perfiles(&mut self) -> Arc<[Perfil]> {
        if let Some((cuando, perfiles)) = &self.perfiles
            && cuando.elapsed() < VIGENCIA_DE_PERFILES
        {
            return Arc::clone(perfiles);
        }
        let perfiles: Arc<[Perfil]> = self.configuracion.perfiles_disponibles().into();
        self.perfiles = Some((Instant::now(), Arc::clone(&perfiles)));
        perfiles
    }

    /// Menú de perfiles bajo el botón «▾»: elegir uno abre una pestaña con él.
    #[allow(deprecated)]
    fn mostrar_menu_perfiles(&mut self, ctx: &egui::Context) {
        let Some(boton) = self.menu_perfiles else {
            return;
        };
        let perfiles = self.perfiles();
        let mut elegido = None;
        let mut proyecto = None;
        let mut guardar = false;
        let mut administrar = false;
        let area = egui::Area::new(egui::Id::new("menu_perfiles"))
            .order(egui::Order::Foreground)
            .fixed_pos(boton.left_bottom())
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(200.0);
                    for (i, perfil) in perfiles.iter().enumerate() {
                        let atajo = if i < 9 {
                            atajos::con_atajo(
                                &self.configuracion.atajos,
                                &format!("perfil_{}", i + 1),
                                "  ",
                            )
                        } else {
                            String::new()
                        };
                        if ui
                            .selectable_label(
                                false,
                                format!("{}  {}{atajo}", icono_de(perfil), perfil.nombre),
                            )
                            .clicked()
                        {
                            elegido = Some(i);
                        }
                    }
                    ui.separator();
                    for Proyecto { nombre, .. } in &self.proyectos {
                        let texto = format!("{}  {nombre}", egui_phosphor::regular::STACK);
                        if ui.selectable_label(false, texto).clicked() {
                            proyecto = Some(nombre.clone());
                        }
                    }
                    if administrador::se_ofrece() {
                        let escudo = egui_phosphor::regular::SHIELD;
                        let texto = format!("{escudo}  Ventana como administrador");
                        administrar = ui
                            .selectable_label(false, texto)
                            .on_hover_text(
                                "Clic derecho en un perfil del panel lateral para elegir otro",
                            )
                            .clicked();
                    }
                    let texto = format!(
                        "{}  Guardar como proyecto",
                        egui_phosphor::regular::FLOPPY_DISK
                    );
                    let hay_terminal = !self.pestanas[self.activa].especial.is_some();
                    if ui
                        .add_enabled(hay_terminal, egui::Button::selectable(false, texto))
                        .clicked()
                    {
                        guardar = true;
                    }
                });
            });
        let fuera = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !area.response.rect.contains(p) && !boton.contains(p))
        });
        if let Some(i) = elegido {
            self.menu_perfiles = None;
            self.nueva_pestana_con(ctx, perfiles[i].clone());
        } else if let Some(nombre) = proyecto {
            self.menu_perfiles = None;
            self.abrir_proyecto(ctx, &nombre);
        } else if administrar {
            self.menu_perfiles = None;
            self.abrir_como_administrador(ctx, None);
        } else if guardar {
            self.menu_perfiles = None;
            self.pedir_guardar_proyecto(ctx);
        } else if fuera || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.menu_perfiles = None;
        }
    }

    /// Guarda lo que quedara a medias en los ajustes al salir de ellos.
    fn terminar_ajustes(&mut self, ctx: &egui::Context) {
        if self.ajustes.hay_pendiente()
            && let Some(nueva) = self.ajustes.guardar_pendiente()
        {
            self.aplicar_ajustes(ctx, nueva);
        }
    }

    /// Lo guardado en Ajustes. Las contraseñas de telnet siguen a sus conexiones.
    fn aplicar_ajustes(&mut self, ctx: &egui::Context, nueva: Configuracion) {
        let cambios = cambios_de_claves(&self.configuracion.perfiles, &nueva.perfiles);
        self.aplicar_configuracion(ctx, nueva);
        for (anterior, siguiente) in cambios {
            if let Some((nombre, usuario)) = siguiente
                && let Some(clave) = clave::leer(&anterior)
                && let Err(error) = clave::guardar(&nombre, &usuario, &clave)
            {
                self.aviso = Some(error);
                continue;
            }
            clave::quitar(&anterior);
        }
    }

    /// Aplica en vivo la configuración guardada desde los ajustes.
    fn aplicar_configuracion(&mut self, ctx: &egui::Context, nueva: Configuracion) {
        tema::aplicar(ctx, &nueva);
        if nueva.fuente != self.configuracion.fuente {
            self.aviso = cargar_fuente(ctx, &nueva.fuente);
        }
        self.tomar_configuracion(nueva);
        self.configuracion_cambiada = true;
    }

    /// Usa una configuración cuyos colores y fuente ya se aplicaron, comunes a todas las ventanas.
    fn tomar_configuracion(&mut self, nueva: Configuracion) {
        self.atajos = Tabla::nueva(&nueva.atajos);
        if nueva.panel_lateral != self.configuracion.panel_lateral {
            self.lateral.visible = nueva.panel_lateral;
        }
        for panel in self.paneles.values_mut() {
            panel.actualizar_atajos(&nueva);
        }
        self.configuracion = nueva;
        self.perfiles = None;
    }

    /// Avisa a los programas que lo piden (modo 1004) de qué panel tiene el foco, si la ventana lo tiene.
    fn avisar_foco(&mut self, ctx: &egui::Context, enfocado: usize) {
        let ventana_activa = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let deseado = ventana_activa.then_some(enfocado);
        if deseado == self.foco_reportado {
            return;
        }
        if let Some(anterior) = self.foco_reportado
            && let Some(panel) = self.paneles.get_mut(&anterior)
        {
            panel.avisar_foco(false);
        }
        if let Some(nuevo) = deseado
            && let Some(panel) = self.paneles.get_mut(&nuevo)
        {
            panel.avisar_foco(true);
        }
        self.foco_reportado = deseado;
    }

    fn titulo_de(&self, pestana: &Pestana) -> String {
        if let Some(especial) = pestana.especial {
            return especial.nombre().to_owned();
        }
        if let Some(nombre) = &pestana.nombre {
            return nombre.clone();
        }
        if let Some(visor) = self.visores.get(&pestana.enfocado) {
            return visor.nombre();
        }
        self.paneles
            .get(&pestana.enfocado)
            .map_or_else(|| "Terminal".to_owned(), titulo_panel)
    }

    /// Una fila por panel, con su estado.
    fn calcular_filas(&mut self) -> Vec<lateral::FilaSesion> {
        let activa = self.activa;
        let enfocado = self.pestanas[activa].enfocado;
        let mut filas = Vec::new();
        for (indice, pestana) in self.pestanas.iter().enumerate() {
            if pestana.especial.is_some() {
                continue;
            }
            for id in pestana.nodo.hojas() {
                let Some(panel) = self.paneles.get(&id) else {
                    continue;
                };
                let agente = panel.agente.as_ref().map(|a| a.nombre);
                let estado = if agente.is_some() && panel.pide_permiso() {
                    lateral::Estado::PidePermiso
                } else {
                    match panel.aviso_actividad {
                        Actividad::Campana => lateral::Estado::Campana,
                        Actividad::Lista => lateral::Estado::Lista,
                        _ if panel.escribiendo() => lateral::Estado::Escribiendo,
                        _ => lateral::Estado::Quieta,
                    }
                };
                let titulo = titulo_panel(panel);
                let carpeta = panel.carpeta().unwrap_or_default();
                let rama = self.lateral.rama_de(&carpeta);
                filas.push(lateral::FilaSesion {
                    en_rama: rama.is_some(),
                    lugar: rama.unwrap_or(if panel.perfil.es_remoto() {
                        tipo_de_conexion(&panel.perfil).to_owned()
                    } else if carpeta == titulo {
                        String::new()
                    } else {
                        carpeta
                    }),
                    inactiva: panel.inactiva(),
                    pestana: indice,
                    panel: id,
                    titulo,
                    icono: icono_de(&panel.perfil),
                    agente,
                    estado,
                    activa: indice == activa && id == enfocado,
                });
            }
        }
        filas
    }

    /// Mira de vez en cuando qué programas corren en los paneles con actividad, para saber en
    /// cuáles hay un agente y avisar de lo que parezca peligroso.
    fn vigilar_procesos(&mut self, ctx: &egui::Context) {
        const CADA: Duration = Duration::from_secs(2);
        const ACTIVO: Duration = Duration::from_secs(10);
        if let Some(resultado) = self.procesos.as_mut().and_then(Consulta::tomar) {
            self.procesos = None;
            let EnPaneles { examen, riesgos } = resultado.unwrap_or_default();
            self.procesos_vistos = examen.vistos;
            // Los de una pestaña que llegó durante el examen no están en él.
            self.procesos_vistos.extend(self.vistos_en_otra.drain());
            self.avisar_riesgos(ctx, riesgos);
            let programas = examen.programas;
            let mut nuevos = Vec::new();
            for (id, panel) in &mut self.paneles {
                // Los que llegaron de otra ventana después de la consulta no están en ella.
                let suyos = panel.pid().and_then(|pid| programas.get(&pid));
                if suyos.is_some_and(|suyos| panel.reconocer_agente(suyos)) {
                    nuevos.push(*id);
                }
            }
            for id in nuevos {
                self.tomar_base(ctx, id, Cuenta::Inicio);
            }
        }
        // Sin actividad no pudo empezar ni terminar ninguno, y Krust sigue en reposo.
        if self.procesos.is_some() || !self.paneles.values().any(|p| p.inactiva() < ACTIVO) {
            return;
        }
        let pasado = self.procesos_en.elapsed();
        if pasado < CADA {
            ctx.request_repaint_after(CADA - pasado);
            return;
        }
        self.procesos_en = Instant::now();
        let pids: Vec<u32> = self.paneles.values().filter_map(Panel::pid).collect();
        let vigilar = self.configuracion.vigilar_procesos;
        let vistos = self.procesos_vistos.clone();
        self.procesos = Some(Consulta::nueva(ctx, move || {
            let mut examen = crate::pty::examinar(&pids, vigilar.then_some(vistos));
            let riesgos = examen
                .nuevos
                .drain(..)
                .filter_map(|l| {
                    let hallazgo = riesgos::revisar_proceso(&l.ruta, &l.argumentos)?;
                    Some((l, hallazgo))
                })
                .collect();
            Some(EnPaneles { examen, riesgos })
        }));
    }

    /// Avisa de los procesos que parecen peligrosos; el clic lleva a su panel. Solo avisa: detenerlos
    /// es decisión del usuario.
    fn avisar_riesgos(
        &mut self,
        ctx: &egui::Context,
        riesgos: Vec<(crate::pty::Lanzado, riesgos::Hallazgo)>,
    ) {
        // Un programa puede lanzar el mismo muchas veces seguidas.
        const PAUSA: Duration = Duration::from_secs(60);
        for (proceso, hallazgo) in riesgos {
            let mut paneles = self.paneles.iter();
            let Some((&id, panel)) = paneles.find(|(_, p)| p.pid() == Some(proceso.raiz)) else {
                continue;
            };
            let clave = (id, hallazgo.tipo);
            let reciente = self.riesgos_avisados.get(&clave);
            if reciente.is_some_and(|antes| antes.elapsed() < PAUSA) {
                continue;
            }
            self.riesgos_avisados.insert(clave, Instant::now());
            let titulo = format!("Posible riesgo: {}", hallazgo.tipo.titulo());
            let texto = format!("{} {}", hallazgo.tipo.motivo(), hallazgo.detalle);
            let riesgo = avisos::Riesgo {
                programa: proceso.nombre.clone(),
                proceso: proceso.nombre,
                detalle: hallazgo.detalle,
                pid: proceso.pid,
            };
            let (motivo, terminal) = (hallazgo.tipo.motivo(), titulo_panel(panel));
            avisos::anotar(&titulo, motivo, id, &terminal, Some(riesgo));
            avisos::mostrar(ctx, &titulo, &texto, id);
        }
    }

    /// Los cambios del agente de ese panel se cuentan desde ahora.
    fn tomar_base(&mut self, ctx: &egui::Context, id: usize, cuenta: Cuenta) {
        let aprobados = self.lateral.aprobados().clone();
        let Some(panel) = self.paneles.get_mut(&id) else {
            return;
        };
        let carpeta = panel.carpeta().unwrap_or_default();
        if let Some(agente) = &mut panel.agente {
            agente.cuenta = cuenta;
            agente.desde = Instant::now();
            agente.base = Some(Consulta::nueva(ctx, move || {
                git::tomar_base(&carpeta, &aprobados).map(Arc::new)
            }));
        }
        self.lateral.olvidar_revision();
    }

    /// Pone el foco en un panel. `false` si no es de esta ventana.
    fn ir_a(&mut self, panel: usize) -> bool {
        let Some(indice) = self
            .pestanas
            .iter()
            .position(|p| p.nodo.hojas().contains(&panel))
        else {
            return false;
        };
        self.activa = indice;
        let pestana = &mut self.pestanas[indice];
        if pestana.ampliado != Some(panel) {
            pestana.ampliado = None;
        }
        pestana.enfocado = panel;
        true
    }

    /// Va a un panel, aunque esté en otra ventana.
    fn saltar_a(&mut self, panel: usize) {
        if !self.ir_a(panel) {
            self.salto = Some(panel);
        }
    }

    /// Va al agente que más urge. `false` si ninguno espera.
    fn ir_al_siguiente_agente(&mut self) -> bool {
        let siguiente = siguiente_agente(self.agentes.iter().chain(&self.agentes_de_otras));
        if let Some(panel) = siguiente {
            self.saltar_a(panel);
        }
        siguiente.is_some()
    }

    fn mostrar_nota(&mut self, ctx: &egui::Context, texto: &str) {
        self.nota = Some((texto.to_owned(), Instant::now() + DURACION_DE_NOTA));
        ctx.request_repaint_after(DURACION_DE_NOTA);
    }

    /// Panel lateral a la izquierda: sesiones de todas las pestañas y archivos del panel con foco.
    fn dibujar_lateral(&mut self, ui: &mut egui::Ui, paleta: &tema::Paleta) {
        /// Con menos ancho, los ajustes, el monitor y los avisos no caben junto al panel.
        const ANCHO_CON_PANEL: f32 = 760.0;
        let ctx = ui.ctx().clone();
        let especial = self.pestanas[self.activa].especial.is_some();
        if especial && ui.available_width() < ANCHO_CON_PANEL {
            return;
        }
        let enfocado = self.pestanas[self.activa].enfocado;
        let filas = std::mem::take(&mut self.filas);
        self.lateral.explorador.terminal_libre = match self.paneles.get(&enfocado) {
            Some(panel) => panel.puede_ir_a_otra_carpeta(),
            None => Err("Ve antes a la terminal."),
        };
        if let Some(panel) = self.paneles.get_mut(&enfocado) {
            if self.lateral.muestra_archivos() {
                self.lateral.remotos.servidor = panel.servidor_reciente();
            }
            let inicial = panel.carpeta().unwrap_or_default();
            self.lateral.refrescar(&ctx, &panel.grilla, &inicial);
            self.ultima_terminal = self.pestanas[self.activa].id;
        }
        let perfiles = self.perfiles();
        let mut salida = None;
        // Con pestañas de ancho fijo, el panel no se estrecha más que la primera: su borde queda
        // justo debajo del de ella.
        let minimo = match self.configuracion.ancho_pestanas {
            AnchoPestanas::Fijo => {
                let margen = f32::from(egui::Frame::side_top_panel(ui.style()).inner_margin.left);
                (margen + self.configuracion.ancho_pestana).clamp(140.0, 520.0)
            }
            AnchoPestanas::Dinamico => 180.0,
        };
        egui::Panel::left("panel_lateral")
            .default_size(260.0)
            .size_range(minimo..=520.0)
            .resizable(true)
            .show(ui, |ui| {
                // El contenido se ciñe al panel: si lo ensanchara, la terminal empezaría más allá
                // de su borde y entre ambos quedaría una franja sin pintar.
                let rect = ui.max_rect();
                ui.allocate_rect(rect, egui::Sense::empty());
                let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(rect));
                let agente = self.paneles.get_mut(&enfocado).and_then(|p| {
                    let carpeta = p.carpeta().unwrap_or_default();
                    p.agente.as_mut().map(|a| (a, carpeta))
                });
                let otras = &self.agentes_de_otras;
                let configuracion = &self.configuracion;
                salida = self.lateral.mostrar(
                    ui,
                    paleta,
                    &filas,
                    otras,
                    agente,
                    (&perfiles, configuracion),
                );
            });
        // Los estados cambian con el tiempo (silencio, permisos): se vuelve a mirar cada segundo.
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        self.teclado_en_lateral |= std::mem::take(&mut self.lateral.fila_elegida);
        self.teclado_en_lateral &= salida.is_none();
        self.atender_lateral(&ctx, salida);
    }

    /// Hace lo que se eligió en el panel lateral o en la ventana de diferencias.
    fn atender_lateral(&mut self, ctx: &egui::Context, salida: Option<lateral::Salida>) {
        match salida {
            Some(lateral::Salida::Ir(panel)) => self.saltar_a(panel),
            Some(lateral::Salida::MarcarRevisado(panel)) => {
                let agente = self.paneles.get_mut(&panel).and_then(|p| p.agente.as_mut());
                let base = agente.and_then(|a| a.base.as_mut()).map(Consulta::revisar);
                let cuenta = match base {
                    Some(Some(Some(_))) => Cuenta::Revision,
                    _ => Cuenta::Seguimiento,
                };
                self.tomar_base(ctx, panel, cuenta);
            }
            Some(lateral::Salida::Copiar(texto)) => ctx.copy_text(texto),
            Some(lateral::Salida::Confiar(raiz)) => {
                if let Err(error) = self.lateral.confiar(&raiz) {
                    self.aviso = Some(error);
                }
                // Los agentes que ya corrían en repositorios sin aprobar aún no tienen base.
                let mut sin_base = Vec::new();
                for (id, panel) in &mut self.paneles {
                    let base = panel.agente.as_mut().and_then(|a| a.base.as_mut());
                    if matches!(base.map(Consulta::revisar), Some(Some(None))) {
                        sin_base.push(*id);
                    }
                }
                for id in sin_base {
                    self.tomar_base(ctx, id, Cuenta::Seguimiento);
                }
            }
            Some(lateral::Salida::NuevaPestana(perfil)) => self.nueva_pestana_con(ctx, perfil),
            Some(lateral::Salida::AbrirVarios {
                perfiles,
                en_paneles,
            }) => self.abrir_varios(ctx, perfiles, en_paneles),
            Some(lateral::Salida::ComoAdministrador(perfil)) => {
                self.abrir_como_administrador(ctx, Some(&perfil));
            }
            Some(lateral::Salida::IrACarpeta(carpeta)) => {
                let enfocado = self.pestanas[self.activa].enfocado;
                let carpeta = carpeta.to_string_lossy().into_owned();
                let resultado = if !panel::es_carpeta_local(&carpeta) {
                    Err("Esa carpeta ya no está en este equipo.")
                } else if let Some(panel) = self.paneles.get_mut(&enfocado) {
                    panel.ir_a_carpeta(&carpeta)
                } else {
                    Ok(())
                };
                if let Err(motivo) = resultado {
                    self.mostrar_nota(ctx, motivo);
                }
            }
            Some(lateral::Salida::TerminalEn(carpeta)) => {
                let perfil = self.configuracion.perfil_por_defecto();
                let carpeta = carpeta.to_string_lossy().into_owned();
                // Desde que se listó pudo cambiar por un enlace a otro equipo.
                if panel::es_carpeta_local(&carpeta) {
                    self.agregar_pestana(ctx, perfil, Some(carpeta));
                } else {
                    self.mostrar_nota(ctx, "Esa carpeta ya no está en este equipo.");
                }
            }
            Some(lateral::Salida::Abrir(destino)) => {
                self.abrir_destino(ctx, destino);
            }
            Some(lateral::Salida::VerRemoto(archivo)) => {
                self.ver(ctx, visor::Origen::Remoto(archivo), None);
            }
            Some(lateral::Salida::Descargar(archivo)) => {
                self.mostrar_nota(ctx, &format!("Descargando «{}»…", archivo.nombre()));
                self.lateral.remotos.descargar(ctx, archivo);
            }
            Some(lateral::Salida::Contar(texto)) => self.mostrar_nota(ctx, &texto),
            Some(lateral::Salida::Servidor(orden, elegido)) => {
                self.atender_servidor(ctx, orden, elegido);
            }
            Some(lateral::Salida::AbrirFuera(destino)) => self.abrir_fuera(&destino),
            Some(lateral::Salida::AbrirEn(editor, ruta, linea)) => {
                if let Err(error) = enlaces::abrir_en(&editor, &ruta, linea) {
                    self.aviso = Some(error);
                }
            }
            Some(lateral::Salida::MostrarEnCarpeta(ruta)) => {
                if let Err(error) = enlaces::mostrar_en_carpeta(&ruta) {
                    self.aviso = Some(error);
                }
            }
            None => {}
        }
    }

    /// El título de la ventana sigue al del panel con foco (OSC 0 y 2).
    fn actualizar_titulo(&mut self, ctx: &egui::Context) {
        let titulo = self.titulo_de(&self.pestanas[self.activa]);
        if titulo != self.titulo_aplicado {
            let completo = if titulo == "Terminal" {
                "Krust".to_owned()
            } else {
                format!("{titulo} — Krust")
            };
            let completo = if administrador::es_administrador() {
                format!("Administrador: {completo}")
            } else {
                completo
            };
            self.titulo_aplicado = titulo;
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(completo));
        }
    }

    /// Barra de pestañas. Sus controles no son enfocables: Tab y Enter son del shell.
    fn dibujar_pestanas(&mut self, ui: &mut egui::Ui, paleta: &tema::Paleta) {
        enum Accion {
            Elegir(usize),
            Mover(usize, i8),
            Cerrar(usize),
            Nueva,
            Ajustes,
            Lateral,
            Menu(egui::Rect),
            Ventana(Control),
            Renombrar(usize),
            /// Llevarla a otra ventana.
            Sacar(usize),
            /// Lo mismo, desde el menú: sin un lugar donde se soltó.
            Separar(usize),
            Duplicar(usize),
            CerrarDemas(usize),
            Reabrir,
            /// Empezar o dejar de guardar su salida, y ver el archivo.
            GuardarSalida(usize),
            MostrarSalida(usize),
            /// Ir a esa terminal.
            Ir(usize),
            Monitor,
            Avisos,
            Buscar,
        }
        let mut accion = None;
        let titulos: Vec<String> = self.pestanas.iter().map(|p| self.titulo_de(p)).collect();
        let alto = ui.spacing().interact_size.y;
        let fuente = tema::letra(ui, 13.0);
        // Al cambiar de pestaña, se desplaza la barra hasta ella.
        let id_activa = self.pestanas.get(self.activa).map(|p| p.id);
        let mostrar_activa = self.pestana_mostrada != id_activa;
        self.pestana_mostrada = id_activa;
        // Si su pestaña se cerró o pasó a otra ventana, no hay nada que renombrar.
        let mut renombrando = self.renombrando.take();
        renombrando = renombrando.filter(|r| self.posicion_de(r.pestana).is_some());

        let ventana = ui.max_rect();
        self.lista_avisos
            .quitar_vistos(self.configuracion.quitar_avisos);
        let sin_ver = avisos::sin_ver();
        egui::Panel::top("pestanas").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let mut rects_pestanas = Vec::new();
                let mut arrastrada = None;
                let mut soltada = None;
                // Los botones de la derecha van siempre a la vista; si las pestañas no caben, se
                // desplazan con la rueda.
                ui.style_mut().always_scroll_the_only_direction = true;
                // En una ventana angosta, primero caben las pestañas.
                let con_lupa =
                    self.configuracion.barra.buscar && ui.available_width() > ANCHO_CON_LUPA;
                let b = self.configuracion.barra;
                let ocultos = [b.ajustes, b.monitor, b.avisos, b.panel_lateral, con_lupa];
                let ocultos = ocultos.iter().filter(|visible| !**visible).count();
                let botones = ANCHO_DE_BOTONES - ANCHO_DE_UN_BOTON * ocultos as f32;
                let ancho = (ui.available_width() - botones).max(60.0);
                egui::ScrollArea::horizontal()
                    .id_salt("lista_pestanas")
                    .max_width(ancho)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
                    .show(ui, |ui| {
                        for (i, titulo) in titulos.iter().enumerate() {
                            let mut recortado: String = titulo.chars().take(24).collect();
                            let mut cortado = recortado.len() < titulo.len();
                            if cortado {
                                recortado.push('…');
                            }
                            let activa = i == self.activa;
                            let tinte = self.pestanas[i]
                                .especial
                                .and_then(|e| e.color(&self.configuracion.colores_pestanas))
                                .map(|c| tema::Tinte::nuevo(paleta, c));
                            let color = match &tinte {
                                Some(tinte) => tinte.texto,
                                None if activa => paleta.texto,
                                None => paleta.texto_tenue,
                            };
                            let galeria =
                                ui.painter()
                                    .layout_no_wrap(recortado, fuente.clone(), color);
                            let ancho = match self.configuracion.ancho_pestanas {
                                AnchoPestanas::Dinamico => galeria.size().x + 16.0 + 24.0 + 12.0,
                                AnchoPestanas::Fijo => self.configuracion.ancho_pestana,
                            };
                            let id_pestana = self.pestanas[i].id;
                            let en_edicion = renombrando
                                .as_ref()
                                .is_some_and(|r| r.pestana == id_pestana);
                            let ancho = if en_edicion { ancho.max(180.0) } else { ancho };
                            let tam = egui::vec2(ancho, alto);
                            let (_, rect) = ui.allocate_space(tam);
                            // Identidad propia y no por posición: si no, al reordenar, el arrastre
                            // pasaría a la vecina y las dos se intercambiarían en cada cuadro.
                            let resp = ui.interact(
                                rect,
                                egui::Id::unique(("pestana", self.pestanas[i].id)),
                                egui::Sense::CLICK | egui::Sense::DRAG,
                            );
                            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            rects_pestanas.push(rect);
                            if activa && mostrar_activa {
                                ui.scroll_to_rect(rect, None);
                            }
                            if resp.drag_stopped() {
                                soltada = Some(i);
                            }
                            if resp.dragged() {
                                arrastrada = Some(i);
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                // Cerca del borde, la barra avanza con la pestaña.
                                ui.scroll_to_rect(rect, None);
                            }
                            let rect_cerrar = egui::Rect::from_min_size(
                                egui::pos2(rect.max.x - 24.0, rect.min.y),
                                egui::vec2(24.0, alto),
                            );
                            let resp_cerrar = ui.interact(
                                rect_cerrar,
                                resp.id.with("cerrar"),
                                egui::Sense::CLICK,
                            );

                            if activa || resp.hovered() || tinte.is_some() {
                                let fondo = match &tinte {
                                    Some(tinte) if activa => tinte.activa,
                                    Some(tinte) if resp.hovered() => tinte.encima,
                                    Some(tinte) => tinte.fondo,
                                    None if activa => paleta.superficie_2,
                                    None => paleta.superficie,
                                };
                                ui.painter().rect_filled(rect, 4.0, fondo);
                            }
                            if activa {
                                let barra = egui::Rect::from_min_size(
                                    egui::pos2(rect.min.x, rect.max.y - 2.0),
                                    egui::vec2(rect.width(), 2.0),
                                );
                                let color = tinte.as_ref().map_or(paleta.primario, |t| t.texto);
                                ui.painter().rect_filled(barra, 0.0, color);
                            }
                            let hojas = self.pestanas[i].nodo.hojas();
                            let mayor = hojas
                                .iter()
                                .filter_map(|id| self.paneles.get(id))
                                .map(|p| p.aviso_actividad)
                                .max()
                                .unwrap_or_default();
                            let punto = match mayor {
                                Actividad::Ninguna => None,
                                Actividad::Trabajando => Some(paleta.texto_tenue),
                                Actividad::Lista => Some(paleta.exito),
                                Actividad::Campana => Some(paleta.advertencia),
                            };
                            let mut estado = match mayor {
                                Actividad::Ninguna => None,
                                Actividad::Trabajando => Some("Trabajando"),
                                Actividad::Lista => Some("Listo"),
                                Actividad::Campana => Some("Pidió atención"),
                            };
                            let icono = |icono: &str, color| {
                                ui.painter().text(
                                    egui::pos2(rect.max.x - 35.0, rect.center().y),
                                    egui::Align2::CENTER_CENTER,
                                    icono,
                                    tema::letra(ui, 13.0),
                                    color,
                                );
                            };
                            let guardando = hojas.iter().any(|id| {
                                let panel = self.paneles.get(id);
                                panel.is_some_and(|p| p.archivo_de_salida().is_some())
                            });
                            let mut suyos = sin_ver.iter().filter(|(id, _)| hojas.contains(id));
                            if let Some(primero) = suyos.next() {
                                let de_riesgo = primero.1 || suyos.any(|(_, riesgo)| *riesgo);
                                if de_riesgo {
                                    estado = Some("Aviso de riesgo sin ver");
                                    icono(egui_phosphor::regular::WARNING, paleta.advertencia);
                                } else {
                                    estado = Some("Aviso sin ver");
                                    let color = punto.unwrap_or(paleta.primario);
                                    icono(egui_phosphor::regular::BELL, color);
                                }
                            } else if guardando && mayor != Actividad::Campana {
                                estado = Some("Se guarda su salida en un archivo");
                                icono(egui_phosphor::regular::RECORD, paleta.peligro);
                            } else if let Some(color) = punto {
                                // Cada estado con su forma, para no depender del color.
                                let centro = egui::pos2(rect.max.x - 36.0, rect.center().y);
                                match mayor {
                                    Actividad::Trabajando => {
                                        let trazo = egui::Stroke::new(1.5, color);
                                        ui.painter().circle_stroke(centro, 3.0, trazo);
                                    }
                                    Actividad::Campana => {
                                        icono(egui_phosphor::regular::WARNING_CIRCLE, color);
                                    }
                                    _ => {
                                        ui.painter().circle_filled(centro, 3.0, color);
                                    }
                                }
                            }
                            // Franja de color del perfil (por ejemplo rojo en producción).
                            let color_perfil = self
                                .paneles
                                .get(&self.pestanas[i].enfocado)
                                .and_then(|p| tema::color_de_texto(&p.perfil.color));
                            if let Some(c) = color_perfil {
                                let franja = egui::Rect::from_min_size(
                                    rect.min,
                                    egui::vec2(3.0, rect.height()),
                                );
                                ui.painter().rect_filled(franja, 1.5, c);
                            }
                            // El título no pasa del botón de cerrar, aunque la pestaña sea fija y estrecha.
                            // Las de Krust no llevan el punto de actividad.
                            let final_libre = if self.pestanas[i].especial.is_some() {
                                26.0
                            } else {
                                44.0
                            };
                            let zona_titulo = egui::Rect::from_min_max(
                                rect.min,
                                egui::pos2(rect.max.x - final_libre, rect.max.y),
                            );
                            if en_edicion {
                                let zona = egui::Rect::from_min_max(
                                    rect.min + egui::vec2(4.0, 3.0),
                                    egui::pos2(rect.max.x - 26.0, rect.max.y - 3.0),
                                );
                                let fin = renombrando
                                    .as_mut()
                                    .and_then(|r| campo_de_nombre(ui, zona, r));
                                if let Some(guardar) = fin
                                    && let Some(hecho) = renombrando.take()
                                    && guardar
                                {
                                    let texto = hecho.texto.trim();
                                    // Sin cambios, el título sigue siendo automático.
                                    if texto != hecho.inicial.trim() {
                                        self.pestanas[i].nombre =
                                            (!texto.is_empty()).then(|| texto.to_owned());
                                    }
                                }
                            } else {
                                let libre = zona_titulo.width() - 8.0;
                                let galeria = if galeria.size().x > libre {
                                    cortado = true;
                                    arbol_git::recortado(ui, titulo, 13.0, color, libre)
                                } else {
                                    galeria
                                };
                                let titulo = cortado.then_some(titulo.as_str());
                                let ayuda: Vec<&str> = titulo.into_iter().chain(estado).collect();
                                if !ayuda.is_empty() {
                                    resp.clone().on_hover_text(ayuda.join("\n"));
                                }
                                ui.painter().with_clip_rect(zona_titulo).galley(
                                    egui::pos2(
                                        rect.min.x + 8.0,
                                        rect.center().y - galeria.size().y / 2.0,
                                    ),
                                    galeria,
                                    color,
                                );
                            }
                            if activa || resp.hovered() {
                                let color_x = if resp_cerrar.hovered() {
                                    paleta.peligro
                                } else {
                                    paleta.texto_tenue
                                };
                                ui.painter().text(
                                    rect_cerrar.center(),
                                    egui::Align2::CENTER_CENTER,
                                    egui_phosphor::regular::X,
                                    tema::letra(ui, 12.0),
                                    color_x,
                                );
                            }

                            let atajos = &self.configuracion.atajos;
                            let es_terminal = !self.pestanas[i].especial.is_some();
                            let hay_otras = self.pestanas.len() > 1;
                            let hay_cerradas = !self.cerradas.is_empty();
                            // Bajo la pestaña y no en el puntero: si este ya salió de la ventana, el
                            // menú quedaría abierto sin verse.
                            let menu = egui::Popup::context_menu(&resp);
                            menu.at_position(rect.left_bottom()).show(|ui| {
                                ui.set_min_width(230.0);
                                let mut opcion = |texto: &str, orden: Option<Orden>, puede, que| {
                                    let atajo = orden
                                        .map(|o| atajos::atajo_de(atajos, o))
                                        .unwrap_or_default();
                                    let boton = egui::Button::new(texto).shortcut_text(atajo);
                                    if ui.add_enabled(puede, boton).clicked() {
                                        accion = Some(que);
                                        ui.close();
                                    }
                                };
                                opcion(
                                    "Renombrar",
                                    Some(Orden::Renombrar),
                                    es_terminal,
                                    Accion::Renombrar(i),
                                );
                                opcion("Duplicar", None, es_terminal, Accion::Duplicar(i));
                                let panel = self.paneles.get(&self.pestanas[i].enfocado);
                                let archivo = panel.and_then(|p| p.archivo_de_salida());
                                let texto = if archivo.is_some() {
                                    "Dejar de guardar la salida"
                                } else {
                                    "Guardar la salida en un archivo"
                                };
                                opcion(
                                    texto,
                                    Some(Orden::GuardarSalida),
                                    panel.is_some(),
                                    Accion::GuardarSalida(i),
                                );
                                if archivo.is_some() {
                                    opcion(
                                        "Mostrar ese archivo en su carpeta",
                                        None,
                                        true,
                                        Accion::MostrarSalida(i),
                                    );
                                }
                                opcion(
                                    "Mover a una ventana nueva",
                                    Some(Orden::Separar),
                                    es_terminal && hay_otras,
                                    Accion::Separar(i),
                                );
                                opcion("Cerrar", None, true, Accion::Cerrar(i));
                                opcion("Cerrar las demás", None, hay_otras, Accion::CerrarDemas(i));
                                opcion(
                                    "Reabrir la última cerrada",
                                    Some(Orden::Reabrir),
                                    hay_cerradas,
                                    Accion::Reabrir,
                                );
                            });

                            if resp_cerrar.clicked() || resp.middle_clicked() {
                                accion = Some(Accion::Cerrar(i));
                            } else if resp.double_clicked() {
                                accion = Some(Accion::Renombrar(i));
                            } else if resp.clicked() || resp.drag_started() {
                                accion = Some(Accion::Elegir(i));
                            }
                        }
                    });
                self.centros = rects_pestanas.iter().map(|r| r.center().x).collect();
                let puntero = ui.ctx().pointer_interact_pos();
                // Alejada de la barra, la pestaña sale de la ventana al soltarla.
                let zona = egui::Rect::from_min_max(
                    ventana.min,
                    egui::pos2(ventana.max.x, ui.max_rect().max.y),
                )
                .expand(DISTANCIA_PARA_SEPARAR);
                let sale = |i: usize| {
                    puntero.is_some_and(|p| !zona.contains(p))
                        && !self.pestanas[i].especial.is_some()
                        && (self.pestanas.len() > 1 || self.hay_otras)
                };
                if let Some(i) = soltada.filter(|i| sale(*i)) {
                    accion = Some(Accion::Sacar(i));
                }
                if let (Some(i), Some(puntero)) = (arrastrada, puntero) {
                    if sale(i) {
                        let texto = if self.pestanas.len() == 1 {
                            "Suéltala sobre la barra de otra ventana para unirla"
                        } else {
                            "Suéltala para abrirla en una ventana nueva"
                        };
                        mostrar_destino(ui.ctx(), ventana, puntero, texto, paleta);
                    } else if i > 0 && puntero.x < rects_pestanas[i - 1].center().x {
                        // Más allá del centro de su vecina, se intercambian.
                        accion = Some(Accion::Mover(i, -1));
                    } else if i + 1 < rects_pestanas.len()
                        && puntero.x > rects_pestanas[i + 1].center().x
                    {
                        accion = Some(Accion::Mover(i, 1));
                    }
                }
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(alto, alto), egui::Sense::CLICK);
                if resp.hovered() {
                    ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
                }
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    egui_phosphor::regular::PLUS,
                    tema::letra(ui, 16.0),
                    paleta.texto,
                );
                let atajos = &self.configuracion.atajos;
                let resp = resp.on_hover_ui(|ui| {
                    let atajo = atajos::atajo_de(atajos, Orden::NuevaPestana);
                    ui.label(if atajo.is_empty() {
                        "Nueva pestaña".to_owned()
                    } else {
                        format!("Nueva pestaña ({atajo})")
                    });
                });
                if resp.clicked() {
                    accion = Some(Accion::Nueva);
                }
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(24.0, alto), egui::Sense::CLICK);
                if resp.hovered() {
                    ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
                }
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    egui_phosphor::regular::CARET_DOWN,
                    tema::letra(ui, 12.0),
                    paleta.texto_tenue,
                );
                let resp = resp.on_hover_text("Elegir perfil");
                if resp.clicked() {
                    accion = Some(Accion::Menu(rect));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // De derecha a izquierda: cerrar, maximizar, minimizar, Ajustes y,
                    // con el espacio que sobra, la zona para arrastrar la ventana.
                    let maximizada = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
                    for control in [Control::Cerrar, Control::Maximizar, Control::Minimizar] {
                        let (rect, resp) =
                            ui.allocate_exact_size(egui::vec2(44.0, alto), egui::Sense::CLICK);
                        let peligro = control == Control::Cerrar;
                        if resp.hovered() {
                            let fondo = if peligro {
                                paleta.peligro
                            } else {
                                paleta.superficie_2
                            };
                            ui.painter().rect_filled(rect, 4.0, fondo);
                        }
                        let color = if peligro && resp.hovered() {
                            paleta.primario_contraste
                        } else {
                            paleta.texto
                        };
                        dibujar_control(ui.painter(), rect.center(), control, maximizada, color);
                        if resp.clicked() {
                            accion = Some(Accion::Ventana(control));
                        }
                    }

                    let barra = self.configuracion.barra;
                    let atajos = &self.configuracion.atajos;
                    let boton = |ui: &mut egui::Ui, icono, nombre, texto, encendido| {
                        let ayuda = atajos::con_atajo(atajos, nombre, texto);
                        boton_de_barra(ui, paleta, icono, encendido)
                            .on_hover_text(ayuda)
                            .clicked()
                    };
                    use egui_phosphor::regular as iconos;
                    if barra.ajustes && boton(ui, iconos::GEAR, "ajustes", "Ajustes", false) {
                        accion = Some(Accion::Ajustes);
                    }
                    if barra.monitor && boton(ui, iconos::PULSE, "monitor", "Monitor", false) {
                        accion = Some(Accion::Monitor);
                    }
                    if barra.avisos {
                        match self.lista_avisos.mostrar(ui, paleta) {
                            Some(lista_avisos::Pedido::Ir(panel)) => {
                                accion = Some(Accion::Ir(panel));
                            }
                            Some(lista_avisos::Pedido::Pestana) => accion = Some(Accion::Avisos),
                            None => {}
                        }
                    }
                    let abierto = self.lateral.visible;
                    let icono = iconos::SIDEBAR_SIMPLE;
                    if barra.panel_lateral
                        && boton(ui, icono, "panel_lateral", "Panel lateral", abierto)
                    {
                        accion = Some(Accion::Lateral);
                    }
                    let lupa = iconos::MAGNIFYING_GLASS;
                    if con_lupa && boton(ui, lupa, "paleta_comandos", "Buscar", false) {
                        accion = Some(Accion::Buscar);
                    }

                    let libre = egui::vec2(ui.available_width().max(0.0), alto);
                    let (_, arrastre) =
                        ui.allocate_exact_size(libre, egui::Sense::CLICK | egui::Sense::DRAG);
                    if arrastre.drag_started() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if arrastre.double_clicked() {
                        accion = Some(Accion::Ventana(Control::Maximizar));
                    }
                });
            });
        });

        self.renombrando = renombrando;
        let ctx = ui.ctx().clone();
        match accion {
            Some(Accion::Duplicar(i)) => self.duplicar_pestana(&ctx, i),
            Some(Accion::CerrarDemas(i)) => {
                self.solicitar_cerrar_las_demas(&ctx, self.pestanas[i].id);
            }
            Some(Accion::Ir(panel)) => self.saltar_a(panel),
            Some(Accion::Reabrir) => self.reabrir_pestana(&ctx),
            Some(Accion::GuardarSalida(i)) => {
                self.alternar_salida(&ctx, self.pestanas[i].enfocado);
            }
            Some(Accion::MostrarSalida(i)) => {
                let panel = self.paneles.get(&self.pestanas[i].enfocado);
                if let Some(ruta) = panel.and_then(|p| p.archivo_de_salida()) {
                    self.aviso = enlaces::mostrar_en_carpeta(ruta).err();
                }
            }
            Some(Accion::Separar(i)) => {
                self.mudanza = Some(Mudanza {
                    pestana: self.pestanas[i].id,
                    lugar: None,
                });
            }
            Some(Accion::Mover(i, paso)) => self.mover_pestana(i, paso),
            Some(Accion::Elegir(i)) => self.activa = i,
            Some(Accion::Sacar(i)) => {
                let lugar = ctx.input(|i| {
                    let v = i.viewport();
                    let origen = v.inner_rect?.min.to_vec2();
                    let escala = v.native_pixels_per_point.unwrap_or(1.0);
                    Some(((origen + i.pointer.interact_pos()?.to_vec2()) * escala).to_pos2())
                });
                self.mudanza = Some(Mudanza {
                    pestana: self.pestanas[i].id,
                    lugar,
                });
            }
            Some(Accion::Renombrar(i)) => self.pedir_renombrar(i),
            Some(Accion::Cerrar(i)) => self.solicitar_cerrar_pestana(&ctx, i),
            Some(Accion::Nueva) => self.nueva_pestana(&ctx),
            Some(Accion::Menu(rect)) => {
                self.leer_proyectos();
                self.menu_perfiles = if self.menu_perfiles.is_some() {
                    None
                } else {
                    Some(rect)
                };
            }
            Some(Accion::Buscar) => self.aplicar(&ctx, Orden::Paleta),
            Some(Accion::Avisos) => {
                self.abrir_especial(Especial::Avisos);
            }
            Some(Accion::Monitor) => {
                self.abrir_especial(Especial::Monitor);
            }
            Some(Accion::Ajustes) => self.abrir_ajustes(),
            Some(Accion::Lateral) => self.lateral.visible = !self.lateral.visible,
            Some(Accion::Ventana(control)) => {
                let maximizada = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(match control {
                    Control::Minimizar => egui::ViewportCommand::Minimized(true),
                    Control::Maximizar => egui::ViewportCommand::Maximized(!maximizada),
                    Control::Cerrar => egui::ViewportCommand::Close,
                });
            }
            None => {}
        }
    }

    /// Barra de estado. Devuelve en qué se hizo clic.
    fn dibujar_estado(&self, ui: &mut egui::Ui, paleta: &tema::Paleta) -> Option<ClicEnEstado> {
        let mut clic = None;
        let agentes = || self.agentes.iter().chain(&self.agentes_de_otras);
        let esperan = agentes().filter(|f| f.te_espera()).count();
        let trabajan = agentes()
            .filter(|f| f.estado == lateral::Estado::Escribiendo)
            .count();
        let total = agentes().count();
        let enfocado = self.paneles.get(&self.pestanas[self.activa].enfocado);
        let aviso = self
            .aviso
            .as_deref()
            .or_else(|| enfocado.and_then(|p| p.aviso.as_deref()));
        egui::Panel::bottom("barra_estado").show(ui, |ui| {
            ui.horizontal(|ui| {
                let nota = self
                    .nota
                    .as_ref()
                    .filter(|(_, hasta)| Instant::now() < *hasta)
                    .map(|(texto, _)| texto.as_str());
                let (texto, color) = match (nota, aviso) {
                    (Some(nota), _) => (nota, paleta.texto),
                    (None, Some(aviso)) => (aviso, paleta.peligro),
                    (None, None) => (
                        concat!("Krust ", env!("CARGO_PKG_VERSION")),
                        paleta.texto_tenue,
                    ),
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(panel) = enfocado {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} × {}",
                                panel.grilla.columnas, panel.grilla.filas
                            ))
                            .color(paleta.texto_tenue),
                        );
                        if panel.perfil.conexion == Conexion::Telnet {
                            ui.add_space(8.0);
                            let texto =
                                format!("{}  Sin cifrar", egui_phosphor::regular::LOCK_OPEN);
                            ui.colored_label(paleta.advertencia, texto).on_hover_text(
                                "Telnet envía todo a la vista, contraseñas incluidas.",
                            );
                        }
                    }
                    if let Some(ruta) = enfocado.and_then(|p| p.archivo_de_salida()) {
                        let icono = egui_phosphor::regular::RECORD;
                        let ayuda = format!(
                            "Se guarda en {}.\nPuede incluir datos privados. Clic para terminar.",
                            ruta.display()
                        );
                        let texto = format!("{icono}  Guardando la salida");
                        if texto_pulsable(ui, texto, paleta.peligro, &ayuda) {
                            clic = Some(ClicEnEstado::Salida);
                        }
                    }
                    if administrador::es_administrador() {
                        ui.add_space(8.0);
                        let escudo = egui_phosphor::regular::SHIELD_WARNING;
                        ui.colored_label(paleta.advertencia, format!("{escudo}  Administrador"))
                            .on_hover_text(
                                "Lo que se ejecute en esta ventana puede cambiar todo el equipo.",
                            );
                    } else if self.pide_administrador == Some(self.pestanas[self.activa].enfocado) {
                        let escudo = egui_phosphor::regular::SHIELD;
                        let texto = format!("{escudo}  Abrir como administrador");
                        let ayuda = "El último comando pide permisos de administrador.\n\
                                     Se abre otra ventana en esta carpeta; el comando no se repite \
                                     solo.";
                        if texto_pulsable(ui, texto, paleta.advertencia, ayuda) {
                            clic = Some(ClicEnEstado::Administrador);
                        }
                    }
                    if let Some(texto) = actualizar::aviso() {
                        let texto = format!("{}  {texto}", egui_phosphor::regular::DOWNLOAD_SIMPLE);
                        if texto_pulsable(ui, texto, paleta.primario, "Ver la versión nueva") {
                            clic = Some(ClicEnEstado::Actualizacion);
                        }
                    }
                    if total > 0 {
                        let cuenta = |n, uno: &str, varios: &str| {
                            (n > 0).then(|| format!("{n} {}", if n == 1 { uno } else { varios }))
                        };
                        let partes: Vec<String> = [
                            cuenta(esperan, "te espera", "te esperan"),
                            cuenta(trabajan, "trabaja", "trabajan"),
                        ]
                        .into_iter()
                        .flatten()
                        .collect();
                        let texto = if partes.is_empty() {
                            cuenta(total, "agente", "agentes").unwrap_or_default()
                        } else {
                            partes.join(" · ")
                        };
                        let color = if esperan > 0 {
                            paleta.advertencia
                        } else {
                            paleta.texto_tenue
                        };
                        let texto = format!("{}  {texto}", egui_phosphor::regular::SPARKLE);
                        if texto_pulsable(ui, texto, color, "Agentes: ir al que te espera") {
                            clic = Some(ClicEnEstado::Agentes);
                        }
                    }
                    // Al final, para que un mensaje largo ocupe solo lo que sobra.
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let texto = egui::RichText::new(texto).color(color);
                        ui.add(egui::Label::new(texto).truncate());
                    });
                });
            });
        });
        clic
    }

    /// Dibuja los paneles de la pestaña activa, las barras entre ellos y gestiona el foco.
    /// Contenido de la pestaña de ajustes y qué hacer con lo que el usuario decida.
    fn dibujar_ajustes(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        match self.ajustes.mostrar(ui, &self.configuracion) {
            Some(ajustes::Resultado::Guardada(nueva)) => self.aplicar_ajustes(&ctx, *nueva),
            Some(ajustes::Resultado::Actualizar) => self.actualizar.abrir(),
            Some(ajustes::Resultado::Recargar) => {
                let (nueva, aviso) = Configuracion::cargar();
                // Con un error en el archivo se sigue como estaba, en vez de volver a los valores
                // por defecto.
                if aviso.is_none() {
                    self.aplicar_configuracion(&ctx, nueva);
                }
                self.ajustes.recargar(&self.configuracion, aviso);
            }
            Some(ajustes::Resultado::Conexion(orden)) => self.atender_servidor(&ctx, orden, None),
            Some(ajustes::Resultado::ProbarAviso) => {
                let panel = self.paneles.keys().next().copied().unwrap_or(SIN_PANEL);
                let texto = "Los avisos funcionan. Haz clic para ir a una terminal.";
                avisos::anotar("Prueba de Krust", texto, panel, "", None);
                avisos::mostrar(&ctx, "Prueba de Krust", texto, panel);
            }
            None => {}
        }
    }

    fn dibujar_paneles(&mut self, ui: &mut egui::Ui, paleta: &tema::Paleta) {
        match self.pestanas[self.activa].especial {
            Some(Especial::Ajustes) => return self.dibujar_ajustes(ui),
            Some(Especial::Avisos) => {
                if let Some(panel) = self.lista_avisos.pestana(ui, paleta) {
                    self.saltar_a(panel);
                }
                return;
            }
            Some(Especial::Ssh) => {
                use gestor_ssh::Pedido;
                let ctx = ui.ctx().clone();
                match self.gestor_ssh.mostrar(ui, paleta, &self.configuracion) {
                    Some(Pedido::Terminal(perfil)) => {
                        self.agregar_pestana(&ctx, perfil, None);
                        self.mostrar_nota(&ctx, "Al terminar, la pestaña se cierra sola.");
                    }
                    Some(Pedido::Conectar(perfil)) => self.nueva_pestana_con(&ctx, perfil),
                    Some(Pedido::Servidor(orden, perfil)) => {
                        self.atender_servidor(&ctx, orden, perfil);
                    }
                    Some(Pedido::MostrarEnCarpeta(ruta)) => {
                        self.aviso = enlaces::mostrar_en_carpeta(&ruta).err();
                    }
                    None => {}
                }
                return;
            }
            Some(Especial::Monitor) => {
                let paneles = self.paneles.values();
                let mut terminales: Vec<(u32, String)> = paneles
                    .filter_map(|p| Some((p.pid()?, titulo_panel(p))))
                    .collect();
                // Lo demás que cuelga de Krust, como las terminales de otra ventana.
                terminales.push((std::process::id(), "Krust (programa)".to_owned()));
                return self.monitor.mostrar(
                    ui,
                    paleta,
                    &terminales,
                    self.configuracion.indicadores,
                );
            }
            None => {}
        }
        let ctx = ui.ctx().clone();
        let area = ui.available_rect_before_wrap();
        let (mut rects, mut divisores) = self.pestanas[self.activa].nodo.repartir(area);
        let enfocado = self.pestanas[self.activa].enfocado;
        // Con un panel ampliado, solo se dibuja ese y ocupa toda la pestaña.
        let ampliado = self.pestanas[self.activa]
            .ampliado
            .filter(|a| rects.iter().any(|(id, _)| id == a));
        if let Some(a) = ampliado {
            rects = vec![(a, area)];
            divisores.clear();
        }
        let varios = rects.len() > 1;
        let en_todos = self.pestanas[self.activa].en_todos && varios;
        let mut nuevo_foco = None;
        let mut pedido = None;
        let mut bordes = Vec::new();
        let mut guardando = Vec::new();
        let sin_dialogos = self.menu_perfiles.is_none()
            && !egui::Popup::is_any_open(&ctx)
            && self.paleta_comandos.is_none()
            && self.renombrando.is_none()
            && !self.hay_dialogo_de_ventana()
            && !self.hay_dialogo_servidor()
            && self.panel_con_pregunta().is_none()
            && !self.hay_confirmacion_a_la_vista()
            && !self.actualizar.abierto
            && !self.lateral.hay_diferencia()
            && !self.teclado_en_lateral;
        let editor_propio = !self.configuracion.editor.trim().is_empty();
        let apariencia = vista_terminal::Apariencia {
            tamano_fuente: self.configuracion.tamano_fuente,
            margen: self.configuracion.margen,
            interlineado: self.configuracion.interlineado,
            cursor_forma: self.configuracion.cursor_forma,
            cursor_parpadeo: self.configuracion.cursor_parpadeo,
            resaltador: resaltado::Resaltador::nuevo(&self.configuracion.resaltado, paleta),
        };

        for (id, rect) in rects {
            let con_foco = id == enfocado;
            if varios {
                let color = if en_todos && self.paneles.contains_key(&id) {
                    paleta.advertencia
                } else if con_foco {
                    paleta.primario
                } else {
                    paleta.borde
                };
                bordes.push((rect, color));
            }
            if let Some(visor) = self.visores.get_mut(&id) {
                let mut hijo = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(id));
                let teclado = con_foco && sin_dialogos;
                let tamano = self.configuracion.tamano_fuente;
                let entorno = visor::Entorno {
                    paleta,
                    tamano_fuente: tamano,
                    teclado,
                    editor_propio,
                    solo: !varios && ampliado.is_none(),
                };
                if let Some(p) = visor.mostrar(&mut hijo, rect, entorno) {
                    pedido = Some((id, p));
                }
                if ui.rect_contains_pointer(rect) && ctx.input(|i| i.pointer.any_pressed()) {
                    nuevo_foco = Some(id);
                }
                continue;
            }
            let Some(panel) = self.paneles.get_mut(&id) else {
                continue;
            };
            if panel.archivo_de_salida().is_some() {
                guardando.push(rect);
            }
            let mut hijo = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            panel.vista.resaltados = match &mut panel.busqueda {
                Some(b) if con_foco => {
                    b.refrescar(&mut panel.grilla);
                    b.visibles(&panel.grilla)
                }
                _ => Vec::new(),
            };
            let medidas = vista_terminal::dibujar(
                &mut hijo,
                &mut panel.grilla,
                paleta,
                &apariencia,
                &mut panel.vista,
                con_foco,
            );
            let (columnas, filas) = (medidas.columnas, medidas.filas);
            if columnas > 0 && filas > 0 {
                panel.pedir_tamano(&ctx, columnas, filas);
            }
            if con_foco && sin_dialogos && panel.busqueda.is_none() {
                // Tab y las flechas son del shell, no de la navegación de egui.
                let respuesta = &medidas.respuesta;
                respuesta.request_focus();
                ctx.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        respuesta.id,
                        egui::EventFilter {
                            tab: true,
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            escape: true,
                        },
                    );
                });
            }
            if con_foco
                && let Some(b) = &mut panel.busqueda
                && b.mostrar(&ctx, rect, paleta, &mut panel.grilla)
            {
                panel.busqueda = None;
            }
            if medidas.respuesta.hovered() && ctx.input(|i| i.pointer.any_pressed()) {
                nuevo_foco = Some(id);
            }
        }
        for (rect, color) in bordes {
            ui.painter().rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(1.0, color),
                egui::StrokeKind::Inside,
            );
        }

        let cartel = if ampliado.is_some() {
            Some(("ampliar_panel", "Panel ampliado", paleta.texto))
        } else if en_todos {
            let texto = "Escribes en todos los paneles";
            Some(("escribir_en_todos", texto, paleta.advertencia))
        } else {
            None
        };
        let mut ocupado = None;
        if let Some((nombre, texto, color)) = cartel {
            let texto = atajos::con_atajo(&self.configuracion.atajos, nombre, texto);
            ocupado = Some(dibujar_cartel(ui, paleta, area, 0.0, texto, color));
        }
        for rect in guardando {
            // Debajo del otro cartel, si le toca el mismo lugar.
            let baja = match ocupado {
                Some(otro) if otro.intersects(rect) => otro.max.y - rect.min.y,
                _ => 0.0,
            };
            let texto = format!("{}  Guardando", egui_phosphor::regular::RECORD);
            dibujar_cartel(ui, paleta, rect, baja, texto, paleta.peligro);
        }

        for divisor in &divisores {
            let id = ui.scope_id().with(("divisor", &divisor.ruta));
            let resp = ui.interact(divisor.zona, id, egui::Sense::DRAG);
            if resp.hovered() || resp.dragged() {
                ctx.set_cursor_icon(match divisor.eje {
                    Eje::Horizontal => egui::CursorIcon::ResizeHorizontal,
                    Eje::Vertical => egui::CursorIcon::ResizeVertical,
                });
            }
            if resp.dragged()
                && let Some(puntero) = resp.interact_pointer_pos()
            {
                let proporcion = disposicion::proporcion_para(divisor, puntero);
                self.pestanas[self.activa]
                    .nodo
                    .fijar_proporcion(&divisor.ruta, proporcion);
            }
            let color = if resp.hovered() || resp.dragged() {
                paleta.primario
            } else {
                paleta.borde
            };
            ui.painter().rect_filled(divisor.zona, 0.0, color);
        }

        if let Some(id) = nuevo_foco {
            self.pestanas[self.activa].enfocado = id;
        }
        match pedido {
            Some((id, visor::Pedido::Cerrar)) => self.cerrar_panel(&ctx, id),
            Some((_, visor::Pedido::Enlace(destino))) => self.abrir_destino(&ctx, destino),
            Some((id, visor::Pedido::Pestana)) => {
                // Primero sale de su pestaña, que sigue con lo demás.
                if let Some(mut visor) = self.visores.remove(&id) {
                    self.quitar_panel(&ctx, id);
                    visor.origen = None;
                    self.pestana_con_visor(visor);
                }
            }
            Some((_, visor::Pedido::Abrir(salida))) => self.atender_lateral(&ctx, Some(salida)),
            None => {}
        }
    }
}

impl AplicacionKrust {
    /// Cierra las terminales del perfil que se quitó, si así se eligió.
    fn cerrar_las_pedidas(&mut self, ctx: &egui::Context) {
        let pedidas: Vec<usize> = self
            .paneles
            .iter()
            .filter_map(|(id, panel)| panel.debe_cerrarse().then_some(*id))
            .collect();
        if pedidas.is_empty() {
            return;
        }
        let mut hojas = self.pestanas.iter().flat_map(|p| p.nodo.hojas());
        if hojas.all(|id| pedidas.contains(&id)) {
            // Sin ninguna pestaña, la ventana se cerraría.
            self.nueva_pestana(ctx);
        }
        for id in pedidas {
            self.quitar_panel(ctx, id);
        }
    }

    /// Lo que hay que hacer aunque la ventana no se vea: leer los shells y avisar de los agentes.
    /// `ventana` es la propia, que puede no ser la que se está dibujando.
    fn atender(&mut self, ctx: &egui::Context, ventana: egui::ViewportId) {
        let paleta = tema::paleta_actual(ctx);
        let (texto, fondo) = (paleta.texto, paleta.fondo);
        let reflujo = self.configuracion.reflujo_lineas;
        for panel in self.paneles.values_mut() {
            panel.grilla.reflujo = reflujo;
            panel.fijar_colores(
                (texto.r(), texto.g(), texto.b()),
                (fondo.r(), fondo.g(), fondo.b()),
            );
        }

        // Todos los shells se leen aunque su pestaña no se vea; los que terminan se cierran.
        let limite = Instant::now() + TIEMPO_DE_LECTURA;
        let terminados: Vec<usize> = self
            .paneles
            .iter_mut()
            .filter_map(|(id, panel)| panel.leer_salida(limite).then_some(*id))
            .collect();
        for id in terminados {
            self.cerrar_panel(ctx, id);
        }
        self.cerrar_las_pedidas(ctx);
        for panel in self.paneles.values_mut() {
            panel.revisar_comando_inicial(ctx);
        }
        if self.pestanas.is_empty() {
            return;
        }
        // Solo copia el panel con foco: los demás podrían cambiar el portapapeles sin que se note.
        let con_foco = self.pestanas[self.activa].enfocado;
        for (id, panel) in &mut self.paneles {
            if let Some(texto) = panel.grilla.portapapeles_osc52.take()
                && self.configuracion.permitir_osc52
                && *id == con_foco
            {
                self.nota = Some((
                    format!(
                        "Un programa copió {} caracteres al portapapeles.",
                        texto.chars().count()
                    ),
                    Instant::now() + DURACION_DE_NOTA,
                ));
                ctx.request_repaint_after(DURACION_DE_NOTA);
                ctx.copy_text(texto);
            }
        }

        self.vigilar_procesos(ctx);
        self.revisar_avisos(ctx, ventana);
        if self.lateral.visible || self.paneles.values().any(|p| p.agente.is_some()) {
            self.filas = self.calcular_filas();
            let con_agente = self.filas.iter().filter(|f| f.agente.is_some());
            self.agentes = con_agente.cloned().collect();
        } else {
            self.agentes.clear();
        }
    }

    /// Un cuadro completo de la ventana.
    fn mostrar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().focused == Some(true)) {
            self.enfocada_en = Instant::now();
        }
        let paleta = tema::paleta_actual(&ctx);

        self.vigilar_cierre_de_ventana(&ctx);
        // Las preguntas de una pestaña no impiden pasar a otra.
        let de_la_pestana = self.panel_con_pregunta().is_some()
            || self.hay_dialogo_servidor()
            || (self.hay_confirmacion_a_la_vista()
                && matches!(
                    self.confirmacion,
                    Some(Confirmacion::Pestana(_) | Confirmacion::Panel(_))
                ));
        let de_la_ventana = self.menu_perfiles.is_some()
            || (self.hay_confirmacion_a_la_vista() && !de_la_pestana)
            || egui::Popup::is_any_open(&ctx)
            || self.actualizar.abierto
            || self.paleta_comandos.is_some()
            || self.renombrando.is_some()
            || self.hay_dialogo_de_ventana()
            || self.lateral.hay_diferencia();
        let ajustes_abiertos = de_la_pestana || de_la_ventana;
        // Mientras se graba un atajo en Ajustes, las teclas son para él.
        let grabando = self.ajustes.grabando_atajo()
            && self
                .pestanas
                .get(self.activa)
                .is_some_and(|p| p.especial == Some(Especial::Ajustes));
        let ordenes = if grabando {
            Vec::new()
        } else {
            self.atajos.consumir(&ctx)
        };
        for orden in ordenes {
            let cambia_de_pestana =
                matches!(orden, Orden::PestanaSiguiente | Orden::PestanaAnterior);
            if de_la_ventana || (de_la_pestana && !cambia_de_pestana) {
                break;
            }
            if self.pestanas.is_empty() {
                break;
            }
            self.aplicar(&ctx, orden);
        }

        self.atender(&ctx, ctx.viewport_id());
        if self.pestanas.is_empty() {
            return;
        }

        let enfocado = self.pestanas[self.activa].enfocado;
        self.avisar_foco(&ctx, enfocado);
        // Se pasó a otra terminal: el teclado es para ella.
        if std::mem::replace(&mut self.foco_anterior, enfocado) != enfocado {
            self.teclado_en_lateral = false;
        }
        if !ajustes_abiertos
            && !self.teclado_en_lateral
            && let Some(panel) = self.paneles.get_mut(&enfocado)
            && panel.busqueda.is_none()
            && let Some(nota) = panel.enviar_entrada(&ctx, self.configuracion.revisar_pegado)
        {
            self.nota = Some((nota, Instant::now() + DURACION_DE_NOTA));
            ctx.request_repaint_after(DURACION_DE_NOTA);
        }
        self.escribir_en_los_demas(&ctx, enfocado);
        if !ajustes_abiertos {
            self.recibir_archivos(&ctx);
        }
        if let Some(nota) = self.lateral.remotos.revisar(&ctx) {
            self.mostrar_nota(&ctx, &nota);
        }
        for panel in self.paneles.values_mut() {
            if let Some(nota) = panel.revisar_envio(&ctx) {
                self.nota = Some((nota, Instant::now() + DURACION_DE_NOTA));
                ctx.request_repaint_after(DURACION_DE_NOTA);
            }
        }
        // Un clic derecho que no se atendió (búsqueda o diálogo abiertos) no debe pegar después.
        for panel in self.paneles.values_mut() {
            panel.vista.clic_derecho = false;
        }

        self.dibujar_pestanas(ui, paleta);
        if administrador::es_administrador() {
            let borde = ui.ctx().content_rect().with_max_y(2.0);
            let capa =
                egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("administrador"));
            let pintor = ui.ctx().layer_painter(capa);
            pintor.rect_filled(borde, 0.0, paleta.advertencia);
        }
        // La acción pudo cerrar la última pestaña; la ventana se cierra al terminar este cuadro.
        if self.pestanas.is_empty() {
            return;
        }
        match self.dibujar_estado(ui, paleta) {
            Some(ClicEnEstado::Agentes) if !self.ir_al_siguiente_agente() => {
                self.lateral.ver_agentes();
            }
            Some(ClicEnEstado::Salida) => self.alternar_salida(&ctx, enfocado),
            Some(ClicEnEstado::Actualizacion) => self.actualizar.abrir(),
            Some(ClicEnEstado::Administrador) => self.abrir_como_administrador(&ctx, None),
            _ => {}
        }
        if self.lateral.visible {
            self.dibujar_lateral(ui, paleta);
        }
        // Sin foco en ninguno de sus botones, o si no cupo, el teclado vuelve a la terminal.
        self.teclado_en_lateral &= !std::mem::take(&mut self.lateral.tomar_teclado)
            && (ctx.memory(|m| m.focused().is_some()) || egui::Popup::is_any_open(&ctx));
        let hojas = self.pestanas[self.activa].nodo.hojas();
        let quitar = self.configuracion.quitar_avisos == QuitarAvisos::AlAbrirlos;
        if let Some(aviso) = lista_avisos::franja(ui, paleta, &hojas, quitar) {
            if self.configuracion.barra.avisos {
                self.lista_avisos.ver(&ctx, aviso);
            } else {
                // Sin la campana en la barra, su lista no tiene dónde abrirse.
                self.lista_avisos.desplegar(aviso);
                self.abrir_especial(Especial::Avisos);
            }
        }
        let central = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let zona = ui.max_rect();
                self.dibujar_paneles(ui, paleta);
                zona
            })
            .inner;
        let mut ventana = ctx.content_rect();
        ventana.min.y = central.min.y;
        let zonas = Zonas {
            ventana,
            pestana: central,
        };
        // Cerrar un visor también puede cerrar la última pestaña.
        if self.pestanas.is_empty() {
            return;
        }

        let pestana = &self.pestanas[self.activa];
        let a_la_vista = match pestana.ampliado {
            Some(ampliado) => vec![ampliado],
            None => pestana.nodo.hojas(),
        };
        for (id, panel) in &self.paneles {
            panel.poner_a_la_vista(a_la_vista.contains(id));
        }

        let mut pasos_zoom = 0;
        for panel in self.paneles.values_mut() {
            panel.enviar_salida_de_vista();
            pasos_zoom += std::mem::take(&mut panel.vista.zoom);
        }
        let pedidos: Vec<_> = self
            .paneles
            .values_mut()
            .filter_map(|panel| panel.vista.abrir.take())
            .collect();
        for destino in pedidos {
            self.abrir_destino(&ctx, destino);
        }
        for _ in 0..pasos_zoom.abs() {
            self.aplicar(&ctx, Orden::Zoom(pasos_zoom.signum() as i8));
        }
        if ctx.input(|i| !i.raw.hovered_files.is_empty())
            && !self.pestanas[self.activa].especial.is_some()
        {
            let texto = if self.paneles.contains_key(&enfocado) {
                "Soltar para escribir la ruta"
            } else {
                "Soltar para ver el archivo"
            };
            let ventana = ctx.content_rect();
            mostrar_destino(&ctx, ventana, ventana.center(), texto, paleta);
        }
        self.mostrar_menu_perfiles(&ctx);
        self.mostrar_confirmacion(&ctx, zonas);
        self.instalar_actualizacion |=
            actualizar::mostrar(&ctx, zonas.ventana, &mut self.actualizar);
        self.mostrar_paleta(&ctx);
        self.mostrar_dialogo_proyecto(&ctx, zonas.ventana);
        self.mostrar_dialogo_guardados(&ctx, zonas.ventana);
        self.mostrar_dialogo_importar(&ctx, zonas.ventana);
        self.mostrar_dialogo_servidor(&ctx, zonas.ventana);
        self.mostrar_pegado_en_duda(&ctx, zonas.pestana);
        let editor_propio = !self.configuracion.editor.trim().is_empty();
        let salida = self.lateral.mostrar_diferencia(&ctx, paleta, editor_propio);
        self.atender_lateral(&ctx, salida);
        bordes_de_ventana(ui, paleta);
        if !self.pestanas.is_empty() {
            self.actualizar_titulo(&ctx);
        }
        // Al cerrar la ventana no habrá otro cuadro: se guarda sin esperar.
        if self.cerrada
            || self
                .pestanas
                .get(self.activa)
                .is_some_and(|p| p.especial != Some(Especial::Ajustes))
        {
            self.terminar_ajustes(&ctx);
        }
    }
}

/// Lo que se dice al quitar un perfil que tiene terminales abiertas.
fn siguen_abiertas(sesiones: usize) -> String {
    match sesiones {
        1 => "Sigue abierta 1 sesión.".to_owned(),
        n => format!("Siguen abiertas {n} sesiones."),
    }
}

/// Botón con ícono de la barra superior. El teclado se queda en la terminal.
fn boton_de_barra(
    ui: &mut egui::Ui,
    paleta: &tema::Paleta,
    icono: &str,
    encendido: bool,
) -> egui::Response {
    let alto = ui.spacing().interact_size.y;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(32.0, alto), egui::Sense::CLICK);
    if resp.hovered() || encendido {
        ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
    }
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        icono,
        tema::letra(ui, 16.0),
        paleta.texto_tenue,
    );
    resp
}

/// Campo para el nombre de una pestaña. `Some(true)` al aceptar con Intro o al pulsar fuera;
/// `Some(false)` con Escape.
fn campo_de_nombre(ui: &mut egui::Ui, zona: egui::Rect, r: &mut Renombrado) -> Option<bool> {
    let id = egui::Id::unique(("renombrar", r.pestana));
    // En una zona aparte: con `ui.put`, la pestaña siguiente empezaría donde acaba el campo.
    let mut hijo = ui.new_child(egui::UiBuilder::new().max_rect(zona));
    let campo = hijo.add_sized(
        zona.size(),
        tema::campo(&mut r.texto)
            .id(id)
            .font(tema::letra(ui, 13.0))
            .margin(egui::Margin::symmetric(4, 2))
            .char_limit(60)
            .hint_text("Título automático"),
    );
    if std::mem::take(&mut r.nuevo) {
        campo.request_focus();
        // Con todo seleccionado, lo que se escriba reemplaza al título.
        let fin = egui::text::CCursor::new(r.texto.chars().count());
        let todo = egui::text::CCursorRange::two(egui::text::CCursor::new(0), fin);
        let mut estado = egui::text_edit::TextEditState::default();
        estado.cursor.set_char_range(Some(todo));
        estado.store(ui.ctx(), id);
        return None;
    }
    campo
        .lost_focus()
        .then(|| !ui.input(|i| i.key_pressed(egui::Key::Escape)))
}

/// El programa está en una lista como `msedge, node`, con o sin su extensión.
fn esta_en_lista(lista: &str, programa: &str) -> bool {
    let limpiar = |nombre: &str| {
        let nombre = nombre.trim().to_lowercase();
        nombre
            .strip_suffix(".exe")
            .map(str::to_owned)
            .unwrap_or(nombre)
    };
    let programa = limpiar(programa);
    lista
        .split(',')
        .map(limpiar)
        .any(|p| !p.is_empty() && p == programa)
}

/// Lo que se puede pulsar en la barra de estado.
enum ClicEnEstado {
    Agentes,
    Actualizacion,
    Administrador,
    /// Dejar de guardar la salida.
    Salida,
}

/// Texto con fondo en la esquina superior derecha de `area`. Devuelve lo que ocupa.
fn dibujar_cartel(
    ui: &egui::Ui,
    paleta: &tema::Paleta,
    area: egui::Rect,
    baja: f32,
    texto: String,
    color: egui::Color32,
) -> egui::Rect {
    let letra = tema::letra(ui, 12.0);
    let galeria = ui.painter().layout_no_wrap(texto, letra, color);
    let tam = galeria.size() + egui::vec2(16.0, 8.0);
    let esquina = egui::pos2(area.max.x - tam.x - 12.0, area.min.y + 8.0 + baja);
    let rect = egui::Rect::from_min_size(esquina, tam);
    let pintor = ui.painter();
    pintor.rect_filled(rect, 4.0, paleta.superficie_2);
    pintor.galley(rect.min + egui::vec2(8.0, 4.0), galeria, color);
    rect
}

fn texto_pulsable(ui: &mut egui::Ui, texto: String, color: egui::Color32, ayuda: &str) -> bool {
    ui.add_space(8.0);
    ui.add(
        egui::Button::new(egui::RichText::new(texto).color(color))
            .frame(false)
            .min_size(egui::vec2(0.0, 24.0))
            .sense(egui::Sense::CLICK),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .on_hover_text(ayuda)
    .clicked()
}

/// Panel del agente al que toca ir: el que sigue al que tiene el foco, y después del último, el
/// primero. Así se pasa por todos aunque ninguno deje de esperar al verlo.
fn siguiente_agente<'a>(
    agentes: impl Iterator<Item = &'a lateral::FilaSesion> + Clone,
) -> Option<usize> {
    let orden = |f: &lateral::FilaSesion| (f.urgencia(), f.panel);
    let esperan = || agentes.clone().filter(|f| f.te_espera());
    let actual = esperan().find(|f| f.activa).map(orden);
    let otros = || esperan().filter(|f| !f.activa).map(orden);
    otros()
        .filter(|o| actual.is_some_and(|a| *o > a))
        .min()
        .or_else(|| otros().min())
        .map(|(_, panel)| panel)
}

/// Junto al puntero, qué pasará al soltar la pestaña. Fuera de la ventana no se puede dibujar: se
/// queda en el borde.
fn mostrar_destino(
    ctx: &egui::Context,
    ventana: egui::Rect,
    puntero: egui::Pos2,
    texto: &str,
    paleta: &tema::Paleta,
) {
    let pintor = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("destino_de_pestana"),
    ));
    let galeria = pintor.layout_no_wrap(
        texto.to_owned(),
        egui::TextStyle::Body.resolve(&ctx.global_style()),
        paleta.texto,
    );
    let tam = galeria.size() + egui::vec2(20.0, 12.0);
    let libre = ventana.shrink(8.0);
    let esquina = (puntero + egui::vec2(12.0, 16.0))
        .min(libre.max - tam)
        .max(libre.min);
    let rect = egui::Rect::from_min_size(esquina, tam);
    pintor.rect(
        rect,
        6.0,
        paleta.superficie_2,
        egui::Stroke::new(1.0, paleta.primario),
        egui::StrokeKind::Inside,
    );
    pintor.galley(rect.min + egui::vec2(10.0, 6.0), galeria, paleta.texto);
}

/// Fuentes de egui más JetBrains Mono, que es la de la terminal si el usuario no elige otra, y
/// los iconos Phosphor, disponibles dentro de cualquier texto.
fn fuentes_base() -> egui::FontDefinitions {
    let mut fuentes = egui::FontDefinitions::default();
    fuentes.font_data.insert(
        "incluida".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../../recursos/fuentes/JetBrainsMonoNerdFontMono-Regular.ttf"
        ))),
    );
    fuentes
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .insert(0, "incluida".to_owned());
    egui_phosphor::add_to_fonts(&mut fuentes, egui_phosphor::Variant::Regular);
    agregar_fuente_de_simbolos(&mut fuentes);
    fuentes
}

/// Fuente de la terminal si el usuario no elige otra, con su negrita. Esta no trae los iconos de
/// Nerd Fonts, que salen de la normal.
fn fuentes_incluidas() -> egui::FontDefinitions {
    let mut fuentes = fuentes_base();
    let negrita = include_bytes!("../../recursos/fuentes/JetBrainsMono-Bold.ttf");
    agregar_negrita(&mut fuentes, egui::FontData::from_static(negrita));
    fuentes
}

fn agregar_negrita(fuentes: &mut egui::FontDefinitions, datos: egui::FontData) {
    let nombre = fuentes::NEGRITA.to_owned();
    // Lo que no tenga la negrita sale con las mismas fuentes que el texto normal.
    let mut familia = fuentes.families[&egui::FontFamily::Monospace].clone();
    familia.insert(0, nombre.clone());
    fuentes
        .families
        .insert(egui::FontFamily::Name(nombre.as_str().into()), familia);
    fuentes.font_data.insert(nombre, std::sync::Arc::new(datos));
}

/// Añade al final de la familia monoespaciada una fuente del sistema con símbolos (flechas,
/// controles multimedia como ⏵, formas), para que no salgan cuadros vacíos en los programas
/// que los usan, como Claude Code.
fn agregar_fuente_de_simbolos(fuentes: &mut egui::FontDefinitions) {
    const CANDIDATAS: [&str; 6] = [
        "C:\\Windows\\Fonts\\seguisym.ttf",
        "C:\\Windows\\Fonts\\seguiemj.ttf",
        "/System/Library/Fonts/Apple Symbols.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        "/usr/share/fonts/dejavu/DejaVuSansMono.ttf",
    ];
    for (i, ruta) in CANDIDATAS.iter().enumerate() {
        let Ok(bytes) = std::fs::read(ruta) else {
            continue;
        };
        let nombre = format!("simbolos{i}");
        fuentes.font_data.insert(
            nombre.clone(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        fuentes
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .push(nombre);
        break;
    }
}

/// Icono que representa a un perfil en el menú.
fn icono_de(perfil: &Perfil) -> &'static str {
    match perfil.conexion {
        Conexion::Telnet => egui_phosphor::regular::PLUGS_CONNECTED,
        Conexion::Serie => egui_phosphor::regular::USB,
        Conexion::Programa if perfil.es_ssh() => egui_phosphor::regular::GLOBE,
        Conexion::Programa => egui_phosphor::regular::TERMINAL_WINDOW,
    }
}

fn tipo_de_conexion(perfil: &Perfil) -> &'static str {
    match perfil.conexion {
        Conexion::Telnet => "Telnet",
        Conexion::Serie => "Puerto serie",
        Conexion::Programa => "SSH",
    }
}

/// Usa la fuente monoespaciada indicada en la configuración en lugar de la incluida.
/// Devuelve un mensaje si no se pudo cargar.
fn cargar_fuente(ctx: &egui::Context, ruta: &str) -> Option<String> {
    let ruta = ruta.trim();
    if ruta.is_empty() {
        ctx.set_fonts(fuentes_incluidas());
        return None;
    }
    let bytes = match fuentes::leer(std::path::Path::new(ruta)) {
        Ok(bytes) => bytes,
        Err(error) => {
            // Sin la fuente del usuario siguen haciendo falta las de base, que traen los iconos.
            ctx.set_fonts(fuentes_incluidas());
            return Some(error);
        }
    };
    let negrita = fuentes::negrita_de(std::path::Path::new(ruta), &bytes);
    let mut fuentes = fuentes_base();
    fuentes.font_data.insert(
        "usuario".to_owned(),
        std::sync::Arc::new(egui::FontData::from_owned(bytes)),
    );
    fuentes
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .insert(0, "usuario".to_owned());
    if let Some(datos) = negrita {
        agregar_negrita(&mut fuentes, datos);
    }
    ctx.set_fonts(fuentes);
    None
}

/// Último componente de una ruta (`C:\\a\\b` da `b`); una unidad sola se deja con su barra.
/// Nombre con el que se muestra un panel: su carpeta, el título del programa o el perfil.
fn titulo_panel(panel: &Panel) -> String {
    if !panel.grilla.directorio.is_empty() {
        carpeta_corta(&panel.grilla.directorio)
    } else {
        let titulo = nombre_corto(&panel.grilla.titulo);
        // Windows pone de título la ruta de `ssh.exe`: el nombre del servidor dice más.
        let sin_titulo = titulo.is_empty() || titulo.eq_ignore_ascii_case("ssh");
        if sin_titulo && panel.perfil.es_remoto() {
            panel.perfil.nombre.clone()
        } else if titulo.is_empty() {
            "Terminal".to_owned()
        } else {
            titulo
        }
    }
}

fn carpeta_corta(ruta: &str) -> String {
    let ultimo = ruta
        .rsplit(['\\', '/'])
        .find(|parte| !parte.is_empty())
        .unwrap_or(ruta);
    if ultimo.ends_with(':') {
        return format!("{ultimo}\\");
    }
    ultimo.to_owned()
}

/// Nombre corto para mostrar en la pestaña: si el título es la ruta de un programa
/// (`C:\...\pwsh.exe`) o de una carpeta, deja solo el último componente.
fn nombre_corto(titulo: &str) -> String {
    // La letra de la interfaz no tiene la marca de los agentes, y su estado ya se muestra aparte.
    let titulo = titulo.trim().trim_start_matches(agentes::es_adorno).trim();
    let es_ruta_windows = {
        let mut c = titulo.chars();
        matches!(
            (c.next(), c.next(), c.next()),
            (Some(letra), Some(':'), Some('\\' | '/')) if letra.is_ascii_alphabetic()
        )
    };
    let es_ruta_unix = titulo.starts_with('/') && !titulo.contains(' ');
    let termina_en_exe = titulo.to_lowercase().ends_with(".exe");
    if !(es_ruta_windows || es_ruta_unix || termina_en_exe) {
        return titulo.to_owned();
    }
    let ultimo = carpeta_corta(titulo);
    let sin_extension = ultimo
        .strip_suffix(".exe")
        .or_else(|| ultimo.strip_suffix(".EXE"))
        .unwrap_or(&ultimo);
    sin_extension.to_owned()
}

/// Sin marco del sistema hacen falta bordes propios para redimensionar la ventana,
/// y una línea fina que la delimite.
fn bordes_de_ventana(ui: &mut egui::Ui, paleta: &tema::Paleta) {
    use egui::ResizeDirection::{
        East, North, NorthEast, NorthWest, South, SouthEast, SouthWest, West,
    };
    let area = ui.max_rect();
    ui.painter().rect_stroke(
        area,
        0.0,
        egui::Stroke::new(1.0, paleta.borde),
        egui::StrokeKind::Inside,
    );
    if ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let (g, e) = (8.0, 4.0); // esquina y borde
    let zonas = [
        (
            North,
            egui::Rect::from_min_max(
                area.min + egui::vec2(g, 0.0),
                egui::pos2(area.max.x - g, area.min.y + e),
            ),
            egui::CursorIcon::ResizeVertical,
        ),
        (
            South,
            egui::Rect::from_min_max(
                egui::pos2(area.min.x + g, area.max.y - e),
                area.max - egui::vec2(g, 0.0),
            ),
            egui::CursorIcon::ResizeVertical,
        ),
        (
            West,
            egui::Rect::from_min_max(
                area.min + egui::vec2(0.0, g),
                egui::pos2(area.min.x + e, area.max.y - g),
            ),
            egui::CursorIcon::ResizeHorizontal,
        ),
        (
            East,
            egui::Rect::from_min_max(
                egui::pos2(area.max.x - e, area.min.y + g),
                area.max - egui::vec2(0.0, g),
            ),
            egui::CursorIcon::ResizeHorizontal,
        ),
        (
            NorthWest,
            egui::Rect::from_min_size(area.min, egui::vec2(g, g)),
            egui::CursorIcon::ResizeNwSe,
        ),
        (
            NorthEast,
            egui::Rect::from_min_size(egui::pos2(area.max.x - g, area.min.y), egui::vec2(g, g)),
            egui::CursorIcon::ResizeNeSw,
        ),
        (
            SouthWest,
            egui::Rect::from_min_size(egui::pos2(area.min.x, area.max.y - g), egui::vec2(g, g)),
            egui::CursorIcon::ResizeNeSw,
        ),
        (
            SouthEast,
            egui::Rect::from_min_size(area.max - egui::vec2(g, g), egui::vec2(g, g)),
            egui::CursorIcon::ResizeNwSe,
        ),
    ];
    for (direccion, rect, icono) in zonas {
        let resp = ui.interact(
            rect,
            ui.scope_id().with(("borde", direccion as u8)),
            egui::Sense::DRAG,
        );
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(icono);
        }
        if resp.drag_started() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::BeginResize(direccion));
        }
    }
}
/// Contraseñas que ya no usa ninguna conexión de telnet, con el nombre y el usuario que pasan a tener
/// si la conexión solo cambió. Nunca lleva la de una conexión a otra.
fn cambios_de_claves(
    antes: &[Perfil],
    ahora: &[Perfil],
) -> Vec<(String, Option<(String, String)>)> {
    let nombre = |p: &Perfil| (p.conexion == Conexion::Telnet).then(|| p.nombre_de_clave());
    let esta = |lista: &[Perfil], cual: &str| {
        let mut nombres = lista.iter().filter_map(nombre);
        nombres.any(|n| n == cual)
    };
    let mut cambios: Vec<(String, Option<(String, String)>)> = Vec::new();
    for (lugar, perfil) in antes.iter().enumerate() {
        let Some(anterior) = nombre(perfil).filter(|n| !esta(ahora, n)) else {
            continue;
        };
        if cambios.iter().any(|(ya, _)| *ya == anterior) {
            continue;
        }
        // Si se quitó o agregó alguna, la del mismo lugar puede ser otra.
        let siguiente = ahora
            .get(lugar)
            .filter(|_| antes.len() == ahora.len())
            .and_then(|p| Some((nombre(p)?, p.usuario.clone())))
            .filter(|(n, _)| !esta(antes, n));
        cambios.push((anterior, siguiente));
    }
    cambios
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_se_cierran_sin_preguntar_los_programas_apuntados() {
        let lista = " MSEdge , node.exe,";
        assert!(esta_en_lista(lista, "msedge.exe"));
        assert!(esta_en_lista(lista, "node"));
        assert!(!esta_en_lista(lista, "nodemon"));
        assert!(!esta_en_lista(lista, ""));
        assert!(!esta_en_lista("", "node"));
    }

    #[test]
    fn arrastrar_una_pestana_la_deja_en_su_nuevo_lugar() {
        let ctx = egui::Context::default();
        let inexistente = Perfil {
            nombre: "Nada".to_owned(),
            programa: "krust-programa-inexistente".to_owned(),
            ..Default::default()
        };
        let configuracion = Configuracion {
            perfiles: vec![inexistente.clone()],
            ssh_desde_config: false,
            ..Default::default()
        };
        let mut app = AplicacionKrust::nueva(
            &ctx,
            Inicio {
                configuracion,
                aviso: None,
                argumentos: Argumentos::default(),
                guardian: None,
                anterior: None,
                primera_vez: false,
            },
        );
        app.agregar_pestana(&ctx, inexistente.clone(), None);
        app.agregar_pestana(&ctx, inexistente, None);
        // Anchos distintos: es el caso en el que una vecina podría volver a intercambiarse.
        for (pestana, nombre) in app
            .pestanas
            .iter_mut()
            .zip(["a", "una bastante larga", "c"])
        {
            pestana.nombre = Some(nombre.to_owned());
        }
        let ids: Vec<usize> = app.pestanas.iter().map(|p| p.id).collect();

        let cuadro = |app: &mut AplicacionKrust, eventos: Vec<egui::Event>| {
            let entrada = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 600.0),
                )),
                events: eventos,
                ..Default::default()
            };
            let paleta = tema::paleta_actual(&ctx);
            ctx.run_ui(entrada, |ui| app.dibujar_pestanas(ui, paleta))
                .textures_delta
                .clear();
        };
        let boton = |x: f32, pressed| egui::Event::PointerButton {
            pos: egui::pos2(x, 16.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mover = |x: f32| egui::Event::PointerMoved(egui::pos2(x, 16.0));

        cuadro(&mut app, vec![mover(20.0)]);
        cuadro(&mut app, vec![boton(20.0, true)]);
        let mut ordenes = Vec::new();
        for paso in 1..=60 {
            cuadro(&mut app, vec![mover(20.0 + paso as f32 * 6.0)]);
            ordenes.push(app.pestanas.iter().map(|p| p.id).collect::<Vec<_>>());
        }
        // Quieta con el botón pulsado, tampoco se mueve.
        for _ in 0..5 {
            cuadro(&mut app, vec![]);
            ordenes.push(app.pestanas.iter().map(|p| p.id).collect());
        }
        cuadro(&mut app, vec![boton(380.0, false)]);
        ordenes.dedup();
        let (a, b, c) = (ids[0], ids[1], ids[2]);
        assert_eq!(ordenes, [vec![a, b, c], vec![b, a, c], vec![b, c, a]]);
        assert_eq!(app.pestanas[app.activa].id, a);
        assert!(app.mudanza.is_none());

        // Lejos de la barra no se reordena: al soltarla pide otra ventana.
        let en = |y| egui::pos2(20.0, y);
        let raton = |y, pressed| egui::Event::PointerButton {
            pos: en(y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        cuadro(&mut app, vec![mover(20.0)]);
        cuadro(&mut app, vec![raton(16.0, true)]);
        for y in [60.0, 150.0, 300.0] {
            cuadro(&mut app, vec![egui::Event::PointerMoved(en(y))]);
        }
        assert!(app.mudanza.is_none());
        cuadro(&mut app, vec![raton(300.0, false)]);
        assert_eq!(app.mudanza.as_ref().map(|m| m.pestana), Some(b));
    }

    #[test]
    fn el_visor_se_reutiliza_no_se_guarda_y_devuelve_el_foco() {
        let ctx = egui::Context::default();
        let mut app = AplicacionKrust::vacia(Configuracion {
            ssh_desde_config: false,
            ..Default::default()
        });
        let perfil = Perfil {
            programa: "krust-programa-inexistente".to_owned(),
            ..Default::default()
        };
        app.agregar_pestana(&ctx, perfil, None);
        let terminal = app.pestanas[0].enfocado;
        let manifiesto = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let destino = |linea| Destino::Archivo {
            ruta: manifiesto.clone(),
            linea,
            columna: None,
        };
        app.abrir_destino(&ctx, destino(None));
        app.abrir_destino(&ctx, destino(Some(3)));
        assert_eq!(app.pestanas[0].nodo.hojas().len(), 2);
        assert_eq!(app.titulo_de(&app.pestanas[0]), "Cargo.toml");
        let (guardadas, _) = app.pestanas_guardadas();
        assert!(matches!(guardadas[0].contenido, NodoGuardado::Panel { .. }));

        let visor = app.pestanas[0].enfocado;
        app.cerrar_panel(&ctx, visor);
        assert_eq!(app.pestanas[0].enfocado, terminal);

        // En su propia pestaña, el mismo archivo no se abre dos veces.
        app.configuracion.abrir_archivos = AbrirArchivos::Pestana;
        app.abrir_destino(&ctx, destino(None));
        app.activa = 0;
        app.abrir_destino(&ctx, destino(Some(3)));
        assert_eq!((app.pestanas.len(), app.activa), (2, 1));
        app.cerrar_panel(&ctx, app.pestanas[1].enfocado);
        assert_eq!(app.pestanas.len(), 1);
        app.configuracion.abrir_archivos = AbrirArchivos::Panel;

        // Si solo queda el visor, la pestaña sigue abierta pero no se recupera.
        app.abrir_destino(&ctx, destino(None));
        app.cerrar_panel(&ctx, terminal);
        assert_eq!(app.pestanas.len(), 1);
        assert!(app.pestanas_guardadas().0.is_empty());
    }

    #[test]
    fn un_archivo_con_cambios_no_se_cierra_ni_se_reemplaza_sin_preguntar() {
        let ctx = egui::Context::default();
        let mut app = AplicacionKrust::vacia(Configuracion {
            ssh_desde_config: false,
            // Ni siquiera si el usuario pidió que no se le pregunte por los programas.
            confirmar_cierre: false,
            ..Default::default()
        });
        let perfil = Perfil {
            programa: "krust-programa-inexistente".to_owned(),
            ..Default::default()
        };
        app.agregar_pestana(&ctx, perfil, None);
        let raiz = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        app.ver_archivo(&ctx, raiz.join("Cargo.toml"), None);
        let visor = app.pestanas[0].enfocado;
        app.visores
            .get_mut(&visor)
            .unwrap()
            .escribir_en_pruebas("x");

        app.solicitar_cerrar_panel(&ctx, visor);
        assert!(app.confirmacion == Some(Confirmacion::Panel(visor)));
        assert_eq!(app.en_uso[0].sin_guardar, ["Cargo.toml"]);
        app.confirmacion = None;
        app.solicitar_cerrar_pestana(&ctx, 0);
        assert!(app.confirmacion.is_some() && app.pestanas.len() == 1);
        assert_eq!(app.en_marcha().len(), 1);

        // Otro archivo va a otro panel, y volver a abrir el mismo no lo lee de nuevo.
        app.ver_archivo(&ctx, raiz.join("README.md"), None);
        assert_eq!(app.pestanas[0].nodo.hojas().len(), 3);
        app.ver_archivo(&ctx, raiz.join("Cargo.toml"), None);
        assert_eq!(app.pestanas[0].enfocado, visor);
        assert!(app.visores[&visor].sin_guardar());
    }

    #[test]
    fn un_proyecto_solo_pone_en_marcha_los_comandos_que_puede() {
        let ctx = egui::Context::default();
        let perfil = |nombre: &str, conexion| Perfil {
            nombre: nombre.to_owned(),
            programa: "krust-programa-inexistente".to_owned(),
            conexion,
            ..Default::default()
        };
        let mut app = AplicacionKrust::vacia(Configuracion {
            perfiles: vec![
                perfil("Shell", Conexion::Programa),
                perfil("Router", Conexion::Telnet),
            ],
            ssh_desde_config: false,
            ..Default::default()
        });
        let panel = |perfil: &str, carpeta: &str| NodoGuardado::Panel {
            perfil: perfil.to_owned(),
            carpeta: carpeta.to_owned(),
        };
        let abrir = |app: &mut AplicacionKrust, contenido| {
            app.proyectos = vec![Proyecto {
                nombre: "P".to_owned(),
                enfocado: 0,
                comandos: vec!["orden".to_owned()],
                contenido,
            }];
            app.abrir_proyecto(&ctx, "P");
            let panel = app.pestanas[app.activa].enfocado;
            app.paneles[&panel].tiene_comando_inicial()
        };
        assert!(abrir(&mut app, panel("Shell", "")));
        assert!(app.nota.is_none());
        assert!(!abrir(&mut app, panel("Router", "")));
        assert!(app.nota.is_none());
        assert!(!abrir(
            &mut app,
            panel("Shell", "krust-carpeta-inexistente")
        ));
        assert!(app.nota.take().is_some());
        assert!(!abrir(&mut app, panel("Perfil borrado", "")));
        assert!(app.nota.is_some());
    }

    #[test]
    fn deja_solo_el_programa_de_una_ruta_de_ejecutable() {
        assert_eq!(
            nombre_corto(
                r"C:\Program Files\WindowsApps\Microsoft.PowerShell_7.7.1.0_x64__8wekyb3d8bbwe\pwsh.exe"
            ),
            "pwsh"
        );
        assert_eq!(
            nombre_corto(r"Administrador: C:\Windows\System32\cmd.exe"),
            "cmd"
        );
    }

    #[test]
    fn deja_el_nombre_de_la_carpeta_de_una_ruta() {
        assert_eq!(nombre_corto(r"C:\Users\ana\projects\krust"), "krust");
        assert_eq!(nombre_corto("/home/piter/proyectos"), "proyectos");
        assert_eq!(nombre_corto(r"C:\"), r"C:\");
    }

    #[test]
    fn no_toca_los_titulos_normales() {
        assert_eq!(nombre_corto("vim notas.txt"), "vim notas.txt");
        assert_eq!(nombre_corto("piter@equipo: ~/src"), "piter@equipo: ~/src");
    }

    #[test]
    fn quita_la_marca_de_claude() {
        assert_eq!(nombre_corto("⠂ Clonar repo"), "Clonar repo");
        assert_eq!(nombre_corto("✳ Clonar repo"), "Clonar repo");
        assert_eq!(nombre_corto("✳\u{fe0f} Clonar repo"), "Clonar repo");
        assert_eq!(nombre_corto("◐ Clonar repo"), "Clonar repo");
        assert_eq!(nombre_corto("¿Qué es ✳?"), "¿Qué es ✳?");
    }

    #[test]
    fn la_clave_de_telnet_sigue_a_su_conexion_y_no_pasa_a_otra() {
        let telnet = |destino: &str| Perfil {
            conexion: Conexion::Telnet,
            destino: destino.to_owned(),
            usuario: "ana".to_owned(),
            ..Perfil::default()
        };
        let clave = |destino: &str| telnet(destino).nombre_de_clave();
        let (a, b, c) = (telnet("a"), telnet("b"), telnet("c"));
        let antes = [a.clone(), b.clone()];
        // Quitada, o cambiada por otro tipo de conexión.
        assert_eq!(
            cambios_de_claves(&antes, std::slice::from_ref(&b)),
            [(clave("a"), None)]
        );
        let otra = [Perfil::default(), b.clone()];
        assert_eq!(cambios_de_claves(&antes, &otra), [(clave("a"), None)]);
        // Corregida en su lugar.
        let corregida = Some((clave("c"), "ana".to_owned()));
        assert_eq!(
            cambios_de_claves(&antes, &[c, b.clone()]),
            [(clave("a"), corregida)]
        );
        // Cambiar el orden no es quitar, y al coincidir con otra se queda la de la otra.
        assert!(cambios_de_claves(&antes, &[b.clone(), a.clone()]).is_empty());
        assert_eq!(
            cambios_de_claves(&antes, &[b.clone(), b]),
            [(clave("a"), None)]
        );
        assert!(cambios_de_claves(&[a.clone(), a.clone()], &[a]).is_empty());
    }
}
