//! Ventana: pestañas, paneles divididos, barra de estado y atajos.

mod ajustes;
mod atajos;
mod busqueda;
mod comandos;
mod disposicion;
mod enlaces;
mod entrada;
mod fuentes;
mod git;
mod lateral;
mod panel;
mod raton;
pub mod tema;
pub use atajos::validar as validar_atajos;
pub use tema::es_color_valido;
mod vista_terminal;

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::argumentos::Argumentos;
use crate::configuracion::{AnchoPestanas, Configuracion, Perfil, falta_powershell_7};
use crate::sesion::{Guardian, NodoGuardado, PestanaGuardada, Sesion, Ventana};
use atajos::{Orden, Tabla};
use disposicion::{Eje, Nodo};
use panel::Actividad;
use panel::Panel;

/// Una pestaña: sus paneles repartidos en un árbol y cuál tiene el foco.
struct Pestana {
    /// Identificador fijo: la posición cambia al mover o cerrar pestañas.
    id: usize,
    nodo: Nodo,
    enfocado: usize,
    /// Es la pestaña de ajustes: no tiene shell, su única hoja es `SIN_PANEL`.
    ajustes: bool,
    /// Panel que ocupa toda la pestaña mientras los demás siguen vivos pero ocultos.
    ampliado: Option<usize>,
    /// Nombre puesto por el usuario; sin él, el título sale de la carpeta o del programa.
    nombre: Option<String>,
}

/// Identificador de hoja que no corresponde a ningún panel (la pestaña de ajustes).
const SIN_PANEL: usize = usize::MAX;

/// Cada cuánto se escribe la sesión, como mucho, mientras hay cambios.
const PAUSA_DE_GUARDADO: Duration = Duration::from_secs(2);

/// Tiempo que cada cuadro dedica, como mucho, a procesar la salida de los shells.
const TIEMPO_DE_LECTURA: Duration = Duration::from_millis(12);

/// Lo que ocupan los botones a la derecha de las pestañas, con algo de barra libre para arrastrar
/// la ventana.
const ANCHO_DE_BOTONES: f32 = 330.0;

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

/// Aplicación principal: pestañas con paneles, cada uno con su shell.
pub struct AplicacionKrust {
    configuracion: Configuracion,
    paneles: HashMap<usize, Panel>,
    pestanas: Vec<Pestana>,
    activa: usize,
    siguiente_id: usize,
    /// Mensaje de la configuración (error al leerla), para la barra de estado.
    aviso: Option<String>,
    /// Última pestaña activa que dibujó la barra.
    pestana_mostrada: Option<usize>,
    /// Perfiles disponibles y cuándo se consultaron: leerlos recorre el PATH y `~/.ssh`.
    perfiles: Option<(Instant, Rc<[Perfil]>)>,
    /// Información pasajera para la barra de estado y hasta cuándo se ve.
    nota: Option<(String, Instant)>,
    titulo_aplicado: String,
    ajustes: ajustes::Ajustes,
    /// Panel al que se avisó por última vez que tenía el foco (modo 1004).
    foco_reportado: Option<usize>,
    /// Botón «▾» sobre el que está abierto el menú de perfiles, si lo está.
    menu_perfiles: Option<egui::Rect>,
    atajos: Tabla,
    lateral: lateral::Lateral,
    /// Cierre pendiente de que el usuario lo confirme.
    confirmacion: Option<Confirmacion>,
    /// Paleta de comandos abierta.
    paleta_comandos: Option<comandos::Paleta>,
    /// Identificador de la pestaña que se está renombrando y el texto escrito hasta ahora.
    renombrando: Option<(usize, String)>,
    /// Programas que cuelgan de los shells al pedir cerrar, para mostrarlos en el aviso.
    programas_en_uso: Vec<String>,
    /// Ya se confirmó (o no hacía falta): el siguiente cierre de ventana no se intercepta.
    cierre_confirmado: bool,
    guardian: Option<Guardian>,
    /// Última sesión escrita, para guardar solo cuando algo cambia.
    sesion_guardada: Sesion,
    revisada_en: Instant,
    /// Ya se pidió un cuadro para cuando termine la pausa de guardado.
    revision_pedida: bool,
}

/// Qué se quiere cerrar cuando se pide confirmación.
#[derive(Clone, Copy)]
enum Confirmacion {
    Ventana,
    /// Identificador de la pestaña, no su posición.
    Pestana(usize),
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
            guardian,
            anterior,
            primera_vez,
        } = inicio;
        tema::aplicar(contexto, &configuracion);
        // El zoom de la fuente lo manejamos nosotros; el de egui escalaría toda la interfaz.
        contexto.options_mut(|o| o.zoom_with_keyboard = false);
        if let Some(error) = cargar_fuente(contexto, &configuracion.fuente) {
            aviso.get_or_insert(error);
        }
        let atajos = Tabla::nueva(&configuracion.atajos);
        let lateral_visible = configuracion.panel_lateral;
        let mut aplicacion = Self {
            configuracion,
            paneles: HashMap::new(),
            pestanas: Vec::new(),
            activa: 0,
            siguiente_id: 0,
            aviso,
            pestana_mostrada: None,
            perfiles: None,
            nota: (primera_vez && falta_powershell_7()).then(|| {
                contexto.request_repaint_after(NOTA_INICIAL);
                (
                    "Se recomienda PowerShell 7: en Ajustes, sección Terminal, está cómo instalarlo.".to_owned(),
                    Instant::now() + NOTA_INICIAL,
                )
            }),
            titulo_aplicado: String::new(),
            ajustes: Default::default(),
            foco_reportado: None,
            menu_perfiles: None,
            atajos,
            lateral: lateral::Lateral::nuevo(lateral_visible),
            confirmacion: None,
            paleta_comandos: None,
            renombrando: None,
            programas_en_uso: Vec::new(),
            cierre_confirmado: false,
            guardian,
            sesion_guardada: Sesion::default(),
            revisada_en: Instant::now(),
            revision_pedida: false,
        };
        aplicacion.ajustes.archivo_leido();
        if let Some(sesion) = anterior {
            aplicacion.recuperar(contexto, sesion);
        }
        if aplicacion.pestanas.is_empty() {
            aplicacion.abrir_lo_pedido(contexto, argumentos);
        }
        aplicacion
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
    fn recuperar(&mut self, ctx: &egui::Context, sesion: Sesion) {
        let perfiles = self.configuracion.perfiles_disponibles();
        for guardada in &sesion.pestanas {
            let nodo = self.recuperar_nodo(ctx, &guardada.contenido, &perfiles);
            let hojas = nodo.hojas();
            let id = self.nuevo_id();
            self.pestanas.push(Pestana {
                id,
                enfocado: *hojas.get(guardada.enfocado).unwrap_or(&hojas[0]),
                nodo,
                ajustes: false,
                ampliado: None,
                nombre: guardada.nombre.clone(),
            });
        }
        self.activa = sesion.activa.min(self.pestanas.len().saturating_sub(1));
        self.sesion_guardada = sesion;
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
                let panel = if perfil.es_ssh() {
                    Panel::en_espera(ctx, &self.configuracion, perfil)
                } else {
                    let carpeta = (!carpeta.is_empty()).then(|| carpeta.clone());
                    Panel::nuevo(ctx, &self.configuracion, perfil, carpeta)
                };
                let id = self.nuevo_id();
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

    /// Estado actual tal como se guardaría.
    fn sesion_actual(&self, ctx: &egui::Context) -> Sesion {
        let mut activa = 0;
        let mut pestanas = Vec::new();
        for (indice, pestana) in self.pestanas.iter().enumerate() {
            if indice == self.activa {
                activa = pestanas.len();
            }
            if pestana.ajustes {
                continue;
            }
            let hojas = pestana.nodo.hojas();
            pestanas.push(PestanaGuardada {
                nombre: pestana.nombre.clone(),
                enfocado: hojas
                    .iter()
                    .position(|id| *id == pestana.enfocado)
                    .unwrap_or(0),
                contenido: self.guardar_nodo(&pestana.nodo),
            });
        }
        Sesion {
            activa: activa.min(pestanas.len().saturating_sub(1)),
            ventana: self.ventana_actual(ctx),
            pestanas,
        }
    }

    fn guardar_nodo(&self, nodo: &Nodo) -> NodoGuardado {
        match nodo {
            Nodo::Hoja(id) => {
                let panel = self.paneles.get(id);
                NodoGuardado::Panel {
                    perfil: panel.map(|p| p.perfil.nombre.clone()).unwrap_or_default(),
                    carpeta: panel.and_then(Panel::carpeta).unwrap_or_default(),
                }
            }
            Nodo::Division {
                eje,
                proporcion,
                primero,
                segundo,
            } => NodoGuardado::Division {
                lado_a_lado: *eje == Eje::Horizontal,
                proporcion: *proporcion,
                primero: Box::new(self.guardar_nodo(primero)),
                segundo: Box::new(self.guardar_nodo(segundo)),
            },
        }
    }

    /// Tamaño de la ventana. Maximizada o minimizada conserva el último tamaño normal.
    fn ventana_actual(&self, ctx: &egui::Context) -> Ventana {
        let anterior = &self.sesion_guardada.ventana;
        let (minimizada, maximizada, rect) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.minimized.unwrap_or(false),
                v.maximized.unwrap_or(false),
                v.inner_rect,
            )
        });
        match rect {
            _ if minimizada => anterior.clone(),
            Some(r) if !maximizada && r.width() >= 480.0 && r.height() >= 240.0 => Ventana {
                ancho: r.width().round(),
                alto: r.height().round(),
                maximizada: false,
            },
            _ => Ventana {
                maximizada,
                ..anterior.clone()
            },
        }
    }

    /// Guarda la sesión si cambió. Sin `ya` espera a que pase la pausa desde la última vez.
    fn guardar_sesion(&mut self, ctx: &egui::Context, ya: bool) {
        let Some(guardian) = &self.guardian else {
            return;
        };
        // Sin terminales (se cerró la última) se conserva lo último guardado.
        if !self.configuracion.restaurar_sesion || self.pestanas.iter().all(|p| p.ajustes) {
            return;
        }
        let pasado = self.revisada_en.elapsed();
        if !ya && pasado < PAUSA_DE_GUARDADO {
            // Se mira de nuevo al terminar la pausa, por si este era el último cuadro.
            if !self.revision_pedida {
                self.revision_pedida = true;
                // El margen evita que el cuadro llegue un poco antes de tiempo y no sirva.
                ctx.request_repaint_after(PAUSA_DE_GUARDADO - pasado + Duration::from_millis(50));
            }
            return;
        }
        self.revision_pedida = false;
        self.revisada_en = Instant::now();
        let actual = self.sesion_actual(ctx);
        if actual == self.sesion_guardada {
            return;
        }
        match guardian.guardar(&actual) {
            Ok(()) => self.sesion_guardada = actual,
            // Queda pendiente: se reintenta después de la pausa.
            Err(error) => {
                self.aviso = Some(error);
                ctx.request_repaint_after(PAUSA_DE_GUARDADO);
            }
        }
    }

    /// Identificador sin usar, para un panel o una pestaña.
    fn nuevo_id(&mut self) -> usize {
        let id = self.siguiente_id;
        self.siguiente_id += 1;
        id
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
        let id = self.nuevo_id();
        self.paneles
            .insert(id, Panel::nuevo(ctx, &self.configuracion, perfil, carpeta));
        id
    }

    fn nueva_pestana(&mut self, ctx: &egui::Context) {
        let perfil = self.configuracion.perfil_por_defecto();
        self.nueva_pestana_con(ctx, perfil);
    }

    /// Abre una pestaña en la carpeta del perfil o, si no fija ninguna, en la del panel con foco.
    fn nueva_pestana_con(&mut self, ctx: &egui::Context, perfil: Perfil) {
        let carpeta = if perfil.directorio.trim().is_empty() {
            self.carpeta_actual()
        } else {
            None
        };
        self.agregar_pestana(ctx, perfil, carpeta);
    }

    /// Carpeta del panel con foco, si se conoce.
    fn carpeta_actual(&self) -> Option<String> {
        let pestana = self.pestanas.get(self.activa)?;
        self.paneles.get(&pestana.enfocado)?.carpeta()
    }

    fn agregar_pestana(&mut self, ctx: &egui::Context, perfil: Perfil, carpeta: Option<String>) {
        let id = self.crear_panel(ctx, perfil, carpeta);
        let id_pestana = self.nuevo_id();
        self.pestanas.push(Pestana {
            id: id_pestana,
            nodo: Nodo::Hoja(id),
            enfocado: id,
            ajustes: false,
            ampliado: None,
            nombre: None,
        });
        self.activa = self.pestanas.len() - 1;
    }

    /// Abre la pestaña de ajustes, o va a ella si ya existe.
    fn abrir_ajustes(&mut self) {
        if let Some(indice) = self.pestanas.iter().position(|p| p.ajustes) {
            self.activa = indice;
            return;
        }
        self.ajustes.abrir(&self.configuracion);
        let id = self.nuevo_id();
        self.pestanas.push(Pestana {
            id,
            nodo: Nodo::Hoja(SIN_PANEL),
            enfocado: SIN_PANEL,
            ajustes: true,
            ampliado: None,
            nombre: None,
        });
        self.activa = self.pestanas.len() - 1;
    }

    fn dividir(&mut self, ctx: &egui::Context, eje: Eje) {
        if self.pestanas[self.activa].ajustes {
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

    /// Cierra un panel; si era el último de su pestaña cierra la pestaña, y si era
    /// la última pestaña cierra la ventana.
    fn cerrar_panel(&mut self, ctx: &egui::Context, id: usize) {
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
        self.paneles.remove(&id);
        let pestana = &mut self.pestanas[indice];
        let nodo = std::mem::replace(&mut pestana.nodo, Nodo::Hoja(usize::MAX));
        match nodo.quitar(id) {
            Some(resto) => {
                pestana.ampliado = None;
                if pestana.enfocado == id {
                    pestana.enfocado = resto.hojas()[0];
                }
                pestana.nodo = resto;
            }
            None => {
                self.pestanas.remove(indice);
                if self.pestanas.is_empty() {
                    self.cierre_confirmado = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
                if self.activa > indice || self.activa >= self.pestanas.len() {
                    self.activa = self.activa.saturating_sub(1);
                }
            }
        }
    }

    /// Alguno de los paneles tiene algo que perder: salida reciente, pantalla completa, SSH o un
    /// programa en marcha dentro del shell (por ejemplo `claude` esperando en su prompt).
    /// Deja en `programas_en_uso` los nombres de esos programas.
    fn hay_algo_en_uso(&mut self, ids: &[usize]) -> bool {
        let paneles: Vec<&Panel> = ids.iter().filter_map(|id| self.paneles.get(id)).collect();
        let ocupado = paneles.iter().any(|p| p.ocupado());
        let pids: Vec<u32> = paneles.iter().filter_map(|p| p.pid()).collect();
        let mut nombres: Vec<String> = crate::pty::programas_hijos(&pids)
            .into_values()
            .flatten()
            .collect();
        nombres.sort();
        nombres.dedup();
        self.programas_en_uso = nombres;
        ocupado || !self.programas_en_uso.is_empty()
    }

    /// Cierra el panel, o pide confirmación si tiene algo en uso.
    fn solicitar_cerrar_panel(&mut self, ctx: &egui::Context, id: usize) {
        if self.configuracion.confirmar_cierre && self.hay_algo_en_uso(&[id]) {
            self.confirmacion = Some(Confirmacion::Panel(id));
        } else {
            self.cerrar_panel(ctx, id);
        }
    }

    fn solicitar_cerrar_pestana(&mut self, ctx: &egui::Context, indice: usize) {
        let ids = self.pestanas[indice].nodo.hojas();
        if self.configuracion.confirmar_cierre && self.hay_algo_en_uso(&ids) {
            self.confirmacion = Some(Confirmacion::Pestana(self.pestanas[indice].id));
        } else {
            self.cerrar_pestana(ctx, indice);
        }
    }

    /// Intercepta el cierre de la ventana si hay varios paneles o alguno está en uso.
    fn vigilar_cierre_de_ventana(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.cierre_confirmado {
            return;
        }
        if !self.configuracion.confirmar_cierre {
            return;
        }
        let todos: Vec<usize> = self.paneles.keys().copied().collect();
        // Se consulta siempre: también llena la lista de programas que muestra el aviso.
        let ocupado = self.hay_algo_en_uso(&todos);
        if ocupado || self.paneles.len() > 1 {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirmacion = Some(Confirmacion::Ventana);
        }
    }

    /// Diálogo «¿Cerrar?»; Intro confirma y Escape cancela.
    fn mostrar_confirmacion(&mut self, ctx: &egui::Context) {
        let Some(que) = self.confirmacion else {
            return;
        };
        // Lo que se iba a cerrar pudo terminar solo mientras el aviso estaba abierto.
        let sigue_abierto = match que {
            Confirmacion::Ventana => true,
            Confirmacion::Pestana(id) => self.posicion_de(id).is_some(),
            Confirmacion::Panel(id) => self.paneles.contains_key(&id),
        };
        if !sigue_abierto {
            self.confirmacion = None;
            return;
        }
        let en_marcha = if self.programas_en_uso.is_empty() {
            String::new()
        } else {
            format!(" En marcha: {}.", self.programas_en_uso.join(", "))
        };
        let mensaje = match que {
            Confirmacion::Ventana if self.paneles.len() == 1 => {
                "La terminal tiene algo en uso. Se cerrará.".to_owned()
            }
            Confirmacion::Ventana => format!(
                "Hay {} terminales abiertas y alguna puede estar en uso. Se cerrarán todas.",
                self.paneles.len()
            ),
            Confirmacion::Pestana(_) => "Esta pestaña tiene algo en uso. Se cerrará.".to_owned(),
            Confirmacion::Panel(_) => "Este panel tiene algo en uso. Se cerrará.".to_owned(),
        };
        let mensaje = format!("{mensaje}{en_marcha}");
        let etiqueta = if matches!(que, Confirmacion::Ventana) {
            "Cerrar Krust"
        } else {
            "Cerrar"
        };
        let mut decision = None;
        egui::Window::new("Confirmar cierre")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(mensaje);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(etiqueta).clicked() {
                        decision = Some(true);
                    }
                    if ui.button("Cancelar").clicked() {
                        decision = Some(false);
                    }
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            decision = Some(true);
        } else if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            decision = Some(false);
        }
        let Some(aceptado) = decision else {
            return;
        };
        self.confirmacion = None;
        if !aceptado {
            return;
        }
        match que {
            Confirmacion::Ventana => {
                self.cierre_confirmado = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Confirmacion::Pestana(id) => {
                if let Some(indice) = self.posicion_de(id) {
                    self.cerrar_pestana(ctx, indice);
                }
            }
            Confirmacion::Panel(id) => self.cerrar_panel(ctx, id),
        }
    }

    fn cerrar_pestana(&mut self, ctx: &egui::Context, indice: usize) {
        for id in self.pestanas[indice].nodo.hojas() {
            self.cerrar_panel(ctx, id);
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
                if let Some(panel) = self.paneles.get_mut(&id) {
                    match &mut panel.busqueda {
                        Some(b) => b.enfocar(),
                        None => panel.busqueda = Some(busqueda::Busqueda::nueva()),
                    }
                }
            }
            Orden::Ajustes => self.abrir_ajustes(),
            Orden::Lateral => self.lateral.visible = !self.lateral.visible,
            Orden::Paleta => self.paleta_comandos = Some(comandos::Paleta::nueva()),
            Orden::Ampliar => {
                let pestana = &mut self.pestanas[self.activa];
                pestana.ampliado = match pestana.ampliado {
                    Some(_) => None,
                    None if pestana.nodo.hojas().len() > 1 && !pestana.ajustes => {
                        Some(pestana.enfocado)
                    }
                    None => None,
                };
            }
            Orden::Renombrar => self.pedir_renombrar(self.activa),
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

    /// Abre el diálogo para renombrar la pestaña `indice`.
    fn pedir_renombrar(&mut self, indice: usize) {
        let Some(pestana) = self.pestanas.get(indice) else {
            return;
        };
        if pestana.ajustes {
            return;
        }
        self.renombrando = Some((pestana.id, self.titulo_de(pestana)));
    }

    fn mostrar_renombrar(&mut self, ctx: &egui::Context) {
        let Some((id, texto)) = &mut self.renombrando else {
            return;
        };
        let id = *id;
        let mut decision = None;
        egui::Window::new("Renombrar pestaña")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                let campo = ui.add(egui::TextEdit::singleline(texto).desired_width(280.0));
                campo.request_focus();
                ui.weak("Déjalo vacío para volver al título automático.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Guardar").clicked() {
                        decision = Some(true);
                    }
                    if ui.button("Cancelar").clicked() {
                        decision = Some(false);
                    }
                });
            });
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
            decision = Some(true);
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            decision = Some(false);
        }
        let Some(guardar) = decision else {
            return;
        };
        let escrito = texto.trim().chars().take(60).collect::<String>();
        self.renombrando = None;
        if guardar && let Some(pestana) = self.pestanas.iter_mut().find(|p| p.id == id) {
            pestana.nombre = (!escrito.is_empty()).then_some(escrito);
        }
    }

    /// Entradas de la paleta de comandos: las órdenes con su atajo, un perfil por entrada y el
    /// archivo de configuración.
    fn entradas_de_paleta(&self) -> Vec<comandos::Entrada> {
        let mut entradas: Vec<comandos::Entrada> = atajos::comandos(&self.configuracion.atajos)
            .into_iter()
            .map(|(orden, etiqueta, atajo)| comandos::Entrada {
                etiqueta: etiqueta.to_owned(),
                atajo,
                accion: comandos::Accion::Orden(orden),
            })
            .collect();
        for (n, perfil) in self.configuracion.perfiles_disponibles().iter().enumerate() {
            entradas.push(comandos::Entrada {
                etiqueta: format!("Nueva pestaña con {}", perfil.nombre),
                atajo: String::new(),
                accion: comandos::Accion::NuevaPestanaCon(n),
            });
        }
        entradas.push(comandos::Entrada {
            etiqueta: "Abrir el archivo de configuración (config.toml)".to_owned(),
            atajo: String::new(),
            accion: comandos::Accion::AbrirConfiguracion,
        });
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
                    comandos::Accion::AbrirConfiguracion => {
                        if let Err(error) = Configuracion::abrir_en_editor() {
                            self.aviso = Some(error);
                        }
                    }
                }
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
    fn revisar_avisos(&mut self, ctx: &egui::Context) {
        let ventana_activa = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let a_la_vista = if ventana_activa {
            self.pestanas[self.activa].nodo.hojas()
        } else {
            Vec::new()
        };
        let mut pendiente = None;
        let mut avisar = false;
        for (id, panel) in &mut self.paneles {
            avisar |= panel.actualizar_aviso(a_la_vista.contains(id), &mut pendiente);
        }
        if avisar && !ventana_activa {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
        if let Some(falta) = pendiente {
            ctx.request_repaint_after(falta);
        }
    }

    /// Perfiles para mostrar en cada cuadro, sin consultarlos cada vez.
    fn perfiles(&mut self) -> Rc<[Perfil]> {
        if let Some((cuando, perfiles)) = &self.perfiles
            && cuando.elapsed() < VIGENCIA_DE_PERFILES
        {
            return Rc::clone(perfiles);
        }
        let perfiles: Rc<[Perfil]> = self.configuracion.perfiles_disponibles().into();
        self.perfiles = Some((Instant::now(), Rc::clone(&perfiles)));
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
        let area = egui::Area::new(egui::Id::new("menu_perfiles"))
            .order(egui::Order::Foreground)
            .fixed_pos(boton.left_bottom())
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(200.0);
                    for (i, perfil) in perfiles.iter().enumerate() {
                        let atajo = if i < 9 {
                            format!("   Ctrl+Mayús+{}", i + 1)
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
        } else if fuera || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.menu_perfiles = None;
        }
    }

    /// Guarda lo que quedara a medias en los ajustes al salir de ellos.
    fn terminar_ajustes(&mut self, ctx: &egui::Context) {
        if self.ajustes.hay_pendiente()
            && let Some(nueva) = self.ajustes.guardar_pendiente()
        {
            self.aplicar_configuracion(ctx, nueva);
        }
    }

    /// Aplica en vivo la configuración guardada desde los ajustes.
    fn aplicar_configuracion(&mut self, ctx: &egui::Context, nueva: Configuracion) {
        tema::aplicar(ctx, &nueva);
        if nueva.fuente != self.configuracion.fuente {
            self.aviso = cargar_fuente(ctx, &nueva.fuente);
        }
        self.atajos = Tabla::nueva(&nueva.atajos);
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
        if pestana.ajustes {
            return "Ajustes".to_owned();
        }
        if let Some(nombre) = &pestana.nombre {
            return nombre.clone();
        }
        self.paneles
            .get(&pestana.enfocado)
            .map_or_else(|| "Terminal".to_owned(), titulo_panel)
    }

    /// Panel lateral a la izquierda: sesiones de todas las pestañas y archivos del panel con foco.
    fn dibujar_lateral(&mut self, ui: &mut egui::Ui, paleta: &tema::Paleta) {
        let ctx = ui.ctx().clone();
        let activa = self.activa;
        let enfocado = self.pestanas[activa].enfocado;
        let mut filas = Vec::new();
        for (indice, pestana) in self.pestanas.iter().enumerate() {
            if pestana.ajustes {
                continue;
            }
            for id in pestana.nodo.hojas() {
                let Some(panel) = self.paneles.get(&id) else {
                    continue;
                };
                let agente = panel.es_agente();
                let estado = if agente && panel.pide_permiso() {
                    lateral::Estado::PidePermiso
                } else {
                    match panel.aviso_actividad {
                        Actividad::Campana => lateral::Estado::Campana,
                        Actividad::Lista => lateral::Estado::Lista,
                        _ if panel.escribiendo() => lateral::Estado::Escribiendo,
                        _ => lateral::Estado::Quieta,
                    }
                };
                filas.push(lateral::FilaSesion {
                    pestana: indice,
                    panel: id,
                    titulo: titulo_panel(panel),
                    icono: icono_de(&panel.perfil),
                    agente,
                    estado,
                    activa: indice == activa && id == enfocado,
                });
            }
        }
        if let Some(panel) = self.paneles.get(&enfocado) {
            self.lateral.refrescar(&ctx, enfocado, &panel.grilla);
        }
        let perfiles = self.perfiles();
        let mut salida = None;
        egui::Panel::left("panel_lateral")
            .default_size(260.0)
            .size_range(230.0..=520.0)
            .resizable(true)
            .show(ui, |ui| {
                salida = self.lateral.mostrar(ui, paleta, &filas, &perfiles);
            });
        // Los estados cambian con el tiempo (silencio, permisos): se vuelve a mirar cada segundo.
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        match salida {
            Some(lateral::Salida::Ir { pestana, panel }) => {
                self.activa = pestana;
                if self.pestanas[pestana].ampliado != Some(panel) {
                    self.pestanas[pestana].ampliado = None;
                }
                self.pestanas[pestana].enfocado = panel;
            }
            Some(lateral::Salida::Copiar(texto)) => ctx.copy_text(texto),
            Some(lateral::Salida::Confiar(raiz)) => {
                if let Err(error) = self.lateral.confiar(&raiz) {
                    self.aviso = Some(error);
                }
            }
            Some(lateral::Salida::NuevaPestana(perfil)) => self.nueva_pestana_con(&ctx, perfil),
            Some(lateral::Salida::Abrir(destino)) => {
                if let Err(error) = enlaces::abrir(&destino, &self.configuracion.editor) {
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
        }
        let mut accion = None;
        let titulos: Vec<String> = self.pestanas.iter().map(|p| self.titulo_de(p)).collect();
        let fuente = egui::FontId::proportional(13.0);
        // Al cambiar de pestaña, se desplaza la barra hasta ella.
        let id_activa = self.pestanas.get(self.activa).map(|p| p.id);
        let mostrar_activa = self.pestana_mostrada != id_activa;
        self.pestana_mostrada = id_activa;

        egui::Panel::top("pestanas").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let mut rects_pestanas = Vec::new();
                let mut arrastrada = None;
                // Los botones de la derecha van siempre a la vista; si las pestañas no caben, se
                // desplazan con la rueda.
                ui.style_mut().always_scroll_the_only_direction = true;
                let ancho = (ui.available_width() - ANCHO_DE_BOTONES).max(60.0);
                egui::ScrollArea::horizontal()
                    .id_salt("lista_pestanas")
                    .max_width(ancho)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
                    .show(ui, |ui| {
                        for (i, titulo) in titulos.iter().enumerate() {
                            let recortado: String = titulo.chars().take(24).collect();
                            let activa = i == self.activa;
                            let color = if activa {
                                paleta.texto
                            } else {
                                paleta.texto_tenue
                            };
                            let galeria =
                                ui.painter()
                                    .layout_no_wrap(recortado, fuente.clone(), color);
                            let ancho = match self.configuracion.ancho_pestanas {
                                AnchoPestanas::Dinamico => galeria.size().x + 16.0 + 24.0 + 12.0,
                                AnchoPestanas::Fijo => self.configuracion.ancho_pestana,
                            };
                            let tam = egui::vec2(ancho, 28.0);
                            let (_, rect) = ui.allocate_space(tam);
                            // Identidad propia y no por posición: si no, al reordenar, el arrastre
                            // pasaría a la vecina y las dos se intercambiarían en cada cuadro.
                            let resp = ui.interact(
                                rect,
                                egui::Id::unique(("pestana", self.pestanas[i].id)),
                                egui::Sense::CLICK | egui::Sense::DRAG,
                            );
                            rects_pestanas.push(rect);
                            if activa && mostrar_activa {
                                ui.scroll_to_rect(rect, None);
                            }
                            if resp.dragged() {
                                arrastrada = Some(i);
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                // Cerca del borde, la barra avanza con la pestaña.
                                ui.scroll_to_rect(rect, None);
                            }
                            let rect_cerrar = egui::Rect::from_min_size(
                                egui::pos2(rect.max.x - 24.0, rect.min.y),
                                egui::vec2(24.0, 28.0),
                            );
                            let resp_cerrar = ui.interact(
                                rect_cerrar,
                                resp.id.with("cerrar"),
                                egui::Sense::CLICK,
                            );

                            if activa || resp.hovered() {
                                let fondo = if activa {
                                    paleta.superficie_2
                                } else {
                                    paleta.superficie
                                };
                                ui.painter().rect_filled(rect, 4.0, fondo);
                            }
                            if activa {
                                let barra = egui::Rect::from_min_size(
                                    egui::pos2(rect.min.x, rect.max.y - 2.0),
                                    egui::vec2(rect.width(), 2.0),
                                );
                                ui.painter().rect_filled(barra, 0.0, paleta.primario);
                            }
                            let mayor = self.pestanas[i]
                                .nodo
                                .hojas()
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
                            if let Some(color_punto) = punto {
                                ui.painter().circle_filled(
                                    egui::pos2(rect.max.x - 36.0, rect.center().y),
                                    3.0,
                                    color_punto,
                                );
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
                            let zona_titulo = egui::Rect::from_min_max(
                                rect.min,
                                egui::pos2(rect.max.x - 44.0, rect.max.y),
                            );
                            ui.painter().with_clip_rect(zona_titulo).galley(
                                egui::pos2(
                                    rect.min.x + 8.0,
                                    rect.center().y - galeria.size().y / 2.0,
                                ),
                                galeria,
                                color,
                            );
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
                                    egui::FontId::proportional(12.0),
                                    color_x,
                                );
                            }

                            if resp_cerrar.clicked() || resp.middle_clicked() {
                                accion = Some(Accion::Cerrar(i));
                            } else if resp.double_clicked() {
                                accion = Some(Accion::Renombrar(i));
                            } else if resp.clicked() || resp.drag_started() {
                                accion = Some(Accion::Elegir(i));
                            }
                        }
                    });
                // Al arrastrar una pestaña más allá del centro de su vecina, se intercambian.
                if let (Some(i), Some(puntero)) = (arrastrada, ui.ctx().pointer_interact_pos()) {
                    if i > 0 && puntero.x < rects_pestanas[i - 1].center().x {
                        accion = Some(Accion::Mover(i, -1));
                    } else if i + 1 < rects_pestanas.len()
                        && puntero.x > rects_pestanas[i + 1].center().x
                    {
                        accion = Some(Accion::Mover(i, 1));
                    }
                }
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::CLICK);
                if resp.hovered() {
                    ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
                }
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    egui_phosphor::regular::PLUS,
                    egui::FontId::proportional(16.0),
                    paleta.texto,
                );
                let resp = resp.on_hover_text("Nueva pestaña (Ctrl+Mayús+T)");
                if resp.clicked() {
                    accion = Some(Accion::Nueva);
                }
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(20.0, 28.0), egui::Sense::CLICK);
                if resp.hovered() {
                    ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
                }
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    egui_phosphor::regular::CARET_DOWN,
                    egui::FontId::proportional(12.0),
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
                            ui.allocate_exact_size(egui::vec2(44.0, 28.0), egui::Sense::CLICK);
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

                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(32.0, 28.0), egui::Sense::CLICK);
                    if resp.hovered() {
                        ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
                    }
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        egui_phosphor::regular::GEAR,
                        egui::FontId::proportional(16.0),
                        paleta.texto_tenue,
                    );
                    let resp = resp.on_hover_text("Ajustes (Ctrl+,)");
                    if resp.clicked() {
                        accion = Some(Accion::Ajustes);
                    }

                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(32.0, 28.0), egui::Sense::CLICK);
                    if resp.hovered() || self.lateral.visible {
                        ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
                    }
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        egui_phosphor::regular::SIDEBAR_SIMPLE,
                        egui::FontId::proportional(16.0),
                        paleta.texto_tenue,
                    );
                    if resp.on_hover_text("Panel lateral (Ctrl+Mayús+B)").clicked() {
                        accion = Some(Accion::Lateral);
                    }

                    let libre = egui::vec2(ui.available_width().max(0.0), 28.0);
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

        let ctx = ui.ctx().clone();
        match accion {
            Some(Accion::Mover(i, paso)) => self.mover_pestana(i, paso),
            Some(Accion::Elegir(i)) => self.activa = i,
            Some(Accion::Renombrar(i)) => self.pedir_renombrar(i),
            Some(Accion::Cerrar(i)) => self.solicitar_cerrar_pestana(&ctx, i),
            Some(Accion::Nueva) => self.nueva_pestana(&ctx),
            Some(Accion::Menu(rect)) => {
                self.menu_perfiles = if self.menu_perfiles.is_some() {
                    None
                } else {
                    Some(rect)
                };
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

    fn dibujar_estado(&self, ui: &mut egui::Ui, paleta: &tema::Paleta) {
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
                    (Some(nota), _) => (nota, paleta.advertencia),
                    (None, Some(aviso)) => (aviso, paleta.peligro),
                    (None, None) => ("Krust", paleta.texto_tenue),
                };
                ui.label(egui::RichText::new(texto).color(color));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(panel) = enfocado {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} × {}",
                                panel.grilla.columnas, panel.grilla.filas
                            ))
                            .color(paleta.texto_tenue),
                        );
                    }
                });
            });
        });
    }

    /// Dibuja los paneles de la pestaña activa, las barras entre ellos y gestiona el foco.
    /// Contenido de la pestaña de ajustes y qué hacer con lo que el usuario decida.
    fn dibujar_ajustes(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        match self.ajustes.mostrar(ui, &self.configuracion) {
            Some(ajustes::Resultado::Guardada(nueva)) => self.aplicar_configuracion(&ctx, *nueva),
            Some(ajustes::Resultado::Recargar) => {
                let (nueva, aviso) = Configuracion::cargar();
                // Con un error en el archivo se sigue como estaba, en vez de volver a los valores
                // por defecto.
                if aviso.is_none() {
                    self.aplicar_configuracion(&ctx, nueva);
                }
                self.ajustes.recargar(&self.configuracion, aviso);
            }
            None => {}
        }
    }

    fn dibujar_paneles(&mut self, ui: &mut egui::Ui, paleta: &tema::Paleta) {
        if self.pestanas[self.activa].ajustes {
            self.dibujar_ajustes(ui);
            return;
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
        let mut nuevo_foco = None;
        let apariencia = vista_terminal::Apariencia {
            tamano_fuente: self.configuracion.tamano_fuente,
            margen: self.configuracion.margen,
            interlineado: self.configuracion.interlineado,
            cursor_forma: self.configuracion.cursor_forma,
            cursor_parpadeo: self.configuracion.cursor_parpadeo,
        };

        for (id, rect) in rects {
            let Some(panel) = self.paneles.get_mut(&id) else {
                continue;
            };
            let con_foco = id == enfocado;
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
            if columnas > 0
                && filas > 0
                && (columnas, filas) != (panel.grilla.columnas, panel.grilla.filas)
            {
                panel.redimensionar(columnas, filas);
            }
            if con_foco
                && self.menu_perfiles.is_none()
                && self.paleta_comandos.is_none()
                && self.renombrando.is_none()
                && panel.busqueda.is_none()
            {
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
            if varios {
                let color = if con_foco {
                    paleta.primario
                } else {
                    paleta.borde
                };
                ui.painter().rect_stroke(
                    rect,
                    0.0,
                    egui::Stroke::new(1.0, color),
                    egui::StrokeKind::Inside,
                );
            }
        }

        if ampliado.is_some() {
            let galeria = ui.painter().layout_no_wrap(
                "Panel ampliado · Ctrl+Mayús+Z para restaurar".to_owned(),
                egui::FontId::proportional(12.0),
                paleta.texto,
            );
            let tam = galeria.size() + egui::vec2(16.0, 8.0);
            let rect = egui::Rect::from_min_size(
                egui::pos2(area.max.x - tam.x - 12.0, area.min.y + 8.0),
                tam,
            );
            ui.painter().rect_filled(rect, 4.0, paleta.superficie_2);
            ui.painter()
                .galley(rect.min + egui::vec2(8.0, 4.0), galeria, paleta.texto);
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
    }
}

impl eframe::App for AplicacionKrust {
    fn ui(&mut self, ui: &mut egui::Ui, _marco: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let paleta = tema::paleta_actual(&ctx);

        self.vigilar_cierre_de_ventana(&ctx);
        let ajustes_abiertos = self.menu_perfiles.is_some()
            || self.confirmacion.is_some()
            || self.paleta_comandos.is_some()
            || self.renombrando.is_some();
        // Mientras se graba un atajo en Ajustes, las teclas son para él.
        let grabando = self.ajustes.grabando_atajo()
            && self.pestanas.get(self.activa).is_some_and(|p| p.ajustes);
        let ordenes = if grabando {
            Vec::new()
        } else {
            self.atajos.consumir(&ctx)
        };
        for orden in ordenes {
            if ajustes_abiertos {
                break;
            }
            if self.pestanas.is_empty() {
                break;
            }
            self.aplicar(&ctx, orden);
        }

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
            self.cerrar_panel(&ctx, id);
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

        self.revisar_avisos(&ctx);

        let enfocado = self.pestanas[self.activa].enfocado;
        self.avisar_foco(&ctx, enfocado);
        if !ajustes_abiertos
            && let Some(panel) = self.paneles.get_mut(&enfocado)
            && panel.busqueda.is_none()
        {
            panel.enviar_entrada(&ctx);
        }
        // Un clic derecho que no se atendió (búsqueda o diálogo abiertos) no debe pegar después.
        for panel in self.paneles.values_mut() {
            panel.vista.clic_derecho = false;
        }

        self.dibujar_pestanas(ui, paleta);
        // La acción pudo cerrar la última pestaña; la ventana se cierra al terminar este cuadro.
        if self.pestanas.is_empty() {
            return;
        }
        self.dibujar_estado(ui, paleta);
        if self.lateral.visible {
            self.dibujar_lateral(ui, paleta);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.dibujar_paneles(ui, paleta));

        let mut pasos_zoom = 0;
        for panel in self.paneles.values_mut() {
            panel.enviar_salida_de_vista();
            pasos_zoom += std::mem::take(&mut panel.vista.zoom);
        }
        let editor = self.configuracion.editor.clone();
        for panel in self.paneles.values_mut() {
            if let Some(destino) = panel.vista.abrir.take()
                && let Err(error) = enlaces::abrir(&destino, &editor)
            {
                self.aviso = Some(error);
            }
        }
        for _ in 0..pasos_zoom.abs() {
            self.aplicar(&ctx, Orden::Zoom(pasos_zoom.signum() as i8));
        }
        self.mostrar_menu_perfiles(&ctx);
        self.mostrar_confirmacion(&ctx);
        self.mostrar_paleta(&ctx);
        self.mostrar_renombrar(&ctx);
        bordes_de_ventana(ui, paleta);
        if !self.pestanas.is_empty() {
            self.actualizar_titulo(&ctx);
        }
        // Al cerrar la ventana no habrá otro cuadro: se guarda sin esperar.
        let cerrando = ctx.input(|i| i.viewport().close_requested());
        if cerrando || self.pestanas.get(self.activa).is_some_and(|p| !p.ajustes) {
            self.terminar_ajustes(&ctx);
        }
        self.guardar_sesion(&ctx, cerrando);
    }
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
    if perfil.es_ssh() {
        egui_phosphor::regular::GLOBE
    } else {
        egui_phosphor::regular::TERMINAL_WINDOW
    }
}

/// Usa la fuente monoespaciada indicada en la configuración en lugar de la incluida.
/// Devuelve un mensaje si no se pudo cargar.
fn cargar_fuente(ctx: &egui::Context, ruta: &str) -> Option<String> {
    let ruta = ruta.trim();
    if ruta.is_empty() {
        ctx.set_fonts(fuentes_base());
        return None;
    }
    let bytes = match fuentes::leer(std::path::Path::new(ruta)) {
        Ok(bytes) => bytes,
        Err(error) => {
            // Sin la fuente del usuario siguen haciendo falta las de base, que traen los iconos.
            ctx.set_fonts(fuentes_base());
            return Some(error);
        }
    };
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
    ctx.set_fonts(fuentes);
    None
}

/// Último componente de una ruta (`C:\\a\\b` da `b`); una unidad sola se deja con su barra.
/// Nombre con el que se muestra un panel: su carpeta, el título del programa o el perfil.
fn titulo_panel(panel: &Panel) -> String {
    if !panel.grilla.directorio.is_empty() {
        carpeta_corta(&panel.grilla.directorio)
    } else if !panel.grilla.titulo.is_empty() {
        nombre_corto(&panel.grilla.titulo)
    } else if panel.perfil.es_ssh() {
        panel.perfil.nombre.clone()
    } else {
        "Terminal".to_owned()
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
    let titulo = titulo.trim();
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
#[cfg(test)]
mod pruebas {
    use super::*;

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
}
