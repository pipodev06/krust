//! Árbol de archivos del servidor de una terminal SSH: ver, descargar y subir. Solo se conecta cuando
//! el usuario lo pide.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eframe::egui;
use egui_phosphor::regular as iconos;

use super::botones::{self, Boton};
use super::consulta::Consulta;
use super::explorador::{fila, sangria, tramos};
use super::lateral::Salida;
use super::monitor::en_bytes;
use super::pegado;
use super::tema::{self, Paleta};
use crate::configuracion::envio::Destino;
use crate::configuracion::remoto::{self, Archivo, Avance, Entrada, Fallo, Lista, SiExiste};

const CADA: Duration = Duration::from_millis(250);
/// Lo que se recuerda de lo ya terminado.
const MAX_TRASLADOS: usize = 20;
/// Archivos que se suben de una vez.
const MAX_SUBIDOS: usize = 20;

type Contenido = Result<(Arc<[Entrada]>, usize), String>;

/// Los archivos de un servidor. Se conservan al cambiar de pestaña.
#[derive(Default)]
struct Arbol {
    /// Carpeta que se muestra; vacía mientras no se sabe cuál es la personal.
    raiz: String,
    /// La última que anunció la terminal.
    anunciada: String,
    abiertas: HashSet<String>,
    leidas: HashMap<String, Contenido>,
    /// Con la carpeta pedida, que al empezar es la vacía.
    leyendo: HashMap<String, Consulta<Result<Lista, String>>>,
}

enum Hecho {
    Descargado(PathBuf),
    Subido,
}

enum Estado {
    Pasando(Consulta<Result<Hecho, Fallo>>),
    Descargado(PathBuf),
    Subido,
    /// Ya hay uno con ese nombre: falta que el usuario decida.
    Existe,
    Fallo(String),
}

/// Un archivo que se baja o se sube.
struct Traslado {
    archivo: Archivo,
    /// De este equipo, si se sube.
    local: Option<PathBuf>,
    avance: Arc<Avance>,
    estado: Estado,
}

/// Al cerrar la ventana se deja de pasar, y lo que quedó a medias se borra.
impl Drop for Traslado {
    fn drop(&mut self) {
        self.avance.cancelado.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct Remotos {
    /// Servidor de la terminal con foco.
    pub servidor: Option<Destino>,
    abiertos: HashMap<Destino, Arbol>,
    traslados: Vec<Traslado>,
}

impl Arbol {
    fn pedir(&mut self, ctx: &egui::Context, servidor: &Destino, carpeta: &str) {
        if self.leyendo.contains_key(carpeta) {
            return;
        }
        let (servidor, ruta) = (servidor.clone(), carpeta.to_owned());
        let consulta = Consulta::nueva(ctx, move || Some(remoto::listar(&servidor, &ruta)));
        self.leyendo.insert(carpeta.to_owned(), consulta);
    }

    fn ir_a(&mut self, ctx: &egui::Context, servidor: &Destino, carpeta: &str) {
        carpeta.clone_into(&mut self.raiz);
        if !self.leidas.contains_key(carpeta) {
            self.pedir(ctx, servidor, carpeta);
        }
    }

    /// Vuelve a leer la carpeta que se muestra y las abiertas que se ven.
    fn recargar(&mut self, ctx: &egui::Context, servidor: &Destino) {
        let base = remoto::unir(&self.raiz, "");
        let mut carpetas = vec![self.raiz.clone()];
        self.abiertas.retain(|a| a.starts_with(&base));
        carpetas.extend(self.abiertas.iter().cloned());
        self.leidas.clear();
        for carpeta in carpetas {
            self.pedir(ctx, servidor, &carpeta);
        }
    }

    fn recoger(&mut self) {
        let mut listas = Vec::new();
        self.leyendo.retain(|pedida, consulta| {
            let Some(lista) = consulta.tomar() else {
                return true;
            };
            let lista = lista.unwrap_or_else(|| Err("Se interrumpió la lectura.".to_owned()));
            listas.push((pedida.clone(), lista));
            false
        });
        for (pedida, lista) in listas {
            match lista {
                Ok(lista) => {
                    // La personal, o un enlace que el servidor resolvió.
                    if pedida == self.raiz {
                        self.raiz.clone_from(&lista.ruta);
                    } else if pedida != lista.ruta {
                        let contenido = (lista.entradas.clone().into(), lista.fuera);
                        self.leidas.insert(pedida, Ok(contenido));
                    }
                    let contenido = (lista.entradas.into(), lista.fuera);
                    self.leidas.insert(lista.ruta, Ok(contenido));
                }
                Err(error) => {
                    self.leidas.insert(pedida, Err(error));
                }
            }
        }
    }
}

impl Remotos {
    /// Va a la carpeta que anunció la terminal, si cambió y ya se están viendo sus archivos.
    pub fn seguir(&mut self, ctx: &egui::Context, anunciada: &str) {
        let Some(servidor) = &self.servidor else {
            return;
        };
        if let Some(arbol) = self.abiertos.get_mut(servidor)
            && anunciada.starts_with('/')
            && arbol.anunciada != anunciada
        {
            anunciada.clone_into(&mut arbol.anunciada);
            arbol.ir_a(ctx, servidor, anunciada);
        }
    }

    pub fn descargar(&mut self, ctx: &egui::Context, archivo: Archivo) {
        self.empezar(ctx, archivo, None, SiExiste::Avisar);
    }

    fn empezar(
        &mut self,
        ctx: &egui::Context,
        archivo: Archivo,
        local: Option<PathBuf>,
        si_existe: SiExiste,
    ) {
        let avance = Arc::<Avance>::default();
        let (suyo, remoto, origen) = (Arc::clone(&avance), archivo.clone(), local.clone());
        let consulta = Consulta::nueva(ctx, move || {
            Some(match origen {
                Some(local) => remoto
                    .subir(&local, &si_existe, &suyo)
                    .map(|()| Hecho::Subido),
                None => carpeta_de_descargas()
                    .and_then(|carpeta| remoto.descargar(&carpeta, &suyo))
                    .map(Hecho::Descargado)
                    .map_err(Fallo::Otro),
            })
        });
        self.traslados.push(Traslado {
            archivo,
            local,
            avance,
            estado: Estado::Pasando(consulta),
        });
        if self.traslados.len() > MAX_TRASLADOS
            && let Some(viejo) = self
                .traslados
                .iter()
                .position(|t| !matches!(t.estado, Estado::Pasando(_) | Estado::Existe))
        {
            self.traslados.remove(viejo);
        }
    }

    /// Sube a `carpeta` los archivos copiados en este equipo. Devuelve por qué no, si no se pudo.
    fn subir_copiado(
        &mut self,
        ctx: &egui::Context,
        servidor: &Destino,
        carpeta: &str,
    ) -> Option<String> {
        let rutas = match pegado::leer().map(pegado::Contenido::en_archivos) {
            Some(Ok(rutas)) => rutas,
            Some(Err(error)) => return Some(error),
            None => Vec::new(),
        };
        if rutas.is_empty() {
            return Some(
                "No hay archivos copiados. Cópialos en el Explorador y vuelve a intentarlo."
                    .to_owned(),
            );
        }
        if rutas.len() > MAX_SUBIDOS {
            return Some(format!("El máximo es {MAX_SUBIDOS} archivos a la vez."));
        }
        if rutas.iter().any(|r| r.is_dir()) {
            return Some("Solo se pueden subir archivos, no carpetas.".to_owned());
        }
        for local in rutas {
            let nombre = local.file_name().unwrap_or_default().to_string_lossy();
            let archivo = Archivo {
                servidor: servidor.clone(),
                ruta: remoto::unir(carpeta, &nombre),
            };
            self.empezar(ctx, archivo, Some(local), SiExiste::Avisar);
        }
        None
    }

    /// Pone al día lo que se está pasando. Devuelve lo que haya que contar.
    pub fn revisar(&mut self, ctx: &egui::Context) -> Option<String> {
        let mut nota = None;
        for traslado in &mut self.traslados {
            let Estado::Pasando(consulta) = &mut traslado.estado else {
                continue;
            };
            let Some(resultado) = consulta.tomar() else {
                ctx.request_repaint_after(CADA);
                continue;
            };
            let nombre = traslado.archivo.nombre();
            let interrumpido = || Err(Fallo::Otro("Se interrumpió.".to_owned()));
            traslado.estado = match resultado.unwrap_or_else(interrumpido) {
                Ok(Hecho::Descargado(ruta)) => {
                    nota = Some(format!("«{nombre}» está en Descargas."));
                    Estado::Descargado(ruta)
                }
                Ok(Hecho::Subido) => {
                    nota = Some(format!("«{nombre}» subido."));
                    let servidor = &traslado.archivo.servidor;
                    if let Some(arbol) = self.abiertos.get_mut(servidor) {
                        arbol.pedir(ctx, servidor, traslado.archivo.carpeta());
                    }
                    Estado::Subido
                }
                Err(Fallo::Existe) => {
                    nota = Some(format!("«{nombre}» ya existe en el servidor."));
                    Estado::Existe
                }
                Err(fallo) => {
                    let texto = fallo.texto();
                    nota = Some(format!("«{nombre}»: {texto}"));
                    Estado::Fallo(texto)
                }
            };
        }
        nota
    }

    /// Dibuja lo del servidor. Devuelve si con eso basta, o si falta mostrar los de este equipo.
    pub fn mostrar(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        salida: &mut Option<Salida>,
    ) -> bool {
        self.lista_de_traslados(ui, paleta, salida);
        let Some(servidor) = self.servidor.clone() else {
            return false;
        };
        let Some(arbol) = self.abiertos.get_mut(&servidor) else {
            let texto = format!("{}  Ver los archivos del servidor", iconos::GLOBE);
            let boton = ui.add_sized(
                [ui.available_width(), ui.spacing().interact_size.y],
                egui::Button::new(texto).truncate(),
            );
            let ayuda = format!(
                "Entra en {} con una conexión aparte. Hace falta una llave.",
                servidor.destino
            );
            if boton.on_hover_text(ayuda).clicked() {
                let mut arbol = Arbol::default();
                arbol.pedir(ui.ctx(), &servidor, "");
                self.abiertos.insert(servidor, arbol);
            }
            ui.add_space(4.0);
            return false;
        };
        arbol.recoger();
        let mut pedido = None;
        cabecera(ui, paleta, &servidor, arbol, &mut pedido);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let raiz = arbol.raiz.clone();
            rama(ui, paleta, &servidor, arbol, &raiz, 0, &mut pedido);
        });
        match pedido {
            Some(Pedido::IrA(carpeta)) => arbol.ir_a(ui.ctx(), &servidor, &carpeta),
            Some(Pedido::Recargar) => arbol.recargar(ui.ctx(), &servidor),
            Some(Pedido::Cerrar) => {
                self.abiertos.remove(&servidor);
            }
            Some(Pedido::Subir(carpeta)) => {
                if let Some(motivo) = self.subir_copiado(ui.ctx(), &servidor, &carpeta) {
                    *salida = Some(Salida::Contar(motivo));
                }
            }
            Some(Pedido::Descargar(archivo)) => self.descargar(ui.ctx(), archivo),
            Some(Pedido::Salida(s)) => *salida = Some(s),
            None => {}
        }
        true
    }

    fn lista_de_traslados(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        salida: &mut Option<Salida>,
    ) {
        if self.traslados.is_empty() {
            return;
        }
        let mut quitar = None;
        let mut reemplazar = None;
        for (lugar, traslado) in self.traslados.iter().enumerate() {
            let sube = traslado.local.is_some();
            let (icono, color, detalle) = match &traslado.estado {
                Estado::Pasando(_) => {
                    let icono = if sube {
                        iconos::UPLOAD_SIMPLE
                    } else {
                        iconos::DOWNLOAD_SIMPLE
                    };
                    (icono, paleta.texto_tenue, avance_en_texto(&traslado.avance))
                }
                Estado::Descargado(_) => (
                    iconos::CHECK_CIRCLE,
                    paleta.exito,
                    "En Descargas".to_owned(),
                ),
                Estado::Subido => (iconos::CHECK_CIRCLE, paleta.exito, "Subido".to_owned()),
                Estado::Existe => (
                    iconos::WARNING,
                    paleta.advertencia,
                    "Ya existe en el servidor".to_owned(),
                ),
                Estado::Fallo(error) => (iconos::X_CIRCLE, paleta.peligro, error.clone()),
            };
            ui.push_id(("traslado", lugar), |ui| {
                fila_al_final(ui, |ui| {
                    let en_curso = matches!(traslado.estado, Estado::Pasando(_));
                    let texto = if en_curso {
                        "Cancelar"
                    } else {
                        "Quitar de la lista"
                    };
                    if Boton::nuevo(iconos::X, texto)
                        .angosto(true)
                        .mostrar(ui)
                        .clicked()
                    {
                        quitar = Some(lugar);
                    }
                    if let Estado::Descargado(ruta) = &traslado.estado
                        && Boton::nuevo(iconos::FOLDER_OPEN, "Mostrar en su carpeta")
                            .angosto(true)
                            .mostrar(ui)
                            .clicked()
                    {
                        *salida = Some(Salida::MostrarEnCarpeta(ruta.clone()));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.colored_label(color, icono);
                        let nombre = traslado.archivo.nombre();
                        ui.add(egui::Label::new(nombre).truncate().selectable(false))
                            .on_hover_text(&traslado.archivo.ruta);
                    });
                });
                let detalle = egui::RichText::new(detalle).size(11.0 * tema::escala(ui));
                ui.add(egui::Label::new(detalle.color(paleta.texto_tenue)).wrap());
                if matches!(traslado.estado, Estado::Existe)
                    && ui
                        .button("Reemplazar")
                        .on_hover_text("El del servidor se pierde")
                        .clicked()
                {
                    reemplazar = Some(lugar);
                }
            });
            ui.add_space(2.0);
        }
        ui.separator();
        if let Some(lugar) = reemplazar {
            let traslado = self.traslados.remove(lugar);
            let (archivo, local) = (traslado.archivo.clone(), traslado.local.clone());
            self.empezar(ui.ctx(), archivo, local, SiExiste::Reemplazar);
        } else if let Some(lugar) = quitar {
            self.traslados.remove(lugar);
        }
    }
}

fn avance_en_texto(avance: &Avance) -> String {
    let total = avance.total.load(Ordering::Relaxed);
    let van = avance.bytes.load(Ordering::Relaxed);
    match (van * 100).checked_div(total) {
        Some(parte) => format!("{} % de {}", parte.min(99), en_bytes(total)),
        None => "Conectando…".to_owned(),
    }
}

fn carpeta_de_descargas() -> Result<PathBuf, String> {
    let carpeta = dirs::download_dir()
        .or_else(dirs::home_dir)
        .ok_or("No se encontró la carpeta de descargas.")?;
    std::fs::create_dir_all(&carpeta)
        .map_err(|e| format!("No se pudo usar {}: {e}", carpeta.display()))?;
    Ok(carpeta)
}

/// Lo que se pidió en el árbol.
enum Pedido {
    IrA(String),
    Recargar,
    /// Dejar de ver los del servidor.
    Cerrar,
    /// Lo copiado, a esa carpeta.
    Subir(String),
    Descargar(Archivo),
    Salida(Salida),
}

fn nombre_de(carpeta: &str) -> String {
    match carpeta.trim_end_matches('/').rsplit('/').next() {
        Some(nombre) if !nombre.is_empty() => nombre.to_owned(),
        _ => "/".to_owned(),
    }
}

fn cabecera(
    ui: &mut egui::Ui,
    paleta: &Paleta,
    servidor: &Destino,
    arbol: &Arbol,
    pedido: &mut Option<Pedido>,
) {
    fila_al_final(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let cerrar = Boton::nuevo(iconos::X, "Dejar de ver los del servidor").angosto(true);
        if cerrar.mostrar(ui).clicked() {
            *pedido = Some(Pedido::Cerrar);
        }
        let recargar = Boton::nuevo(iconos::ARROW_CLOCKWISE, "Recargar").angosto(true);
        if recargar.mostrar(ui).clicked() {
            *pedido = Some(Pedido::Recargar);
        }
        let subir = Boton::nuevo(iconos::UPLOAD_SIMPLE, "Subir lo copiado")
            .ayuda("Copia archivos en este equipo y súbelos a esta carpeta")
            .angosto(true)
            .puede(!arbol.raiz.is_empty());
        if subir.mostrar(ui).clicked() {
            *pedido = Some(Pedido::Subir(arbol.raiz.clone()));
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let texto = format!("{}  {}", iconos::GLOBE, servidor.destino);
            ui.add(egui::Label::new(texto).truncate().selectable(false))
                .on_hover_text(&servidor.destino);
        });
    });
    if arbol.raiz.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let superior = remoto::superior(&arbol.raiz);
        let subir = Boton::nuevo(iconos::ARROW_UP, "Carpeta superior")
            .angosto(true)
            .puede(superior.is_some());
        if subir.mostrar(ui).clicked()
            && let Some(superior) = superior
        {
            *pedido = Some(Pedido::IrA(superior.to_owned()));
        }
        ui.add_space(4.0);
        let superiores: Vec<(String, String)> =
            std::iter::successors(superior, |c| remoto::superior(c))
                .map(|c| (nombre_de(c), c.to_owned()))
                .collect();
        let actual = nombre_de(&arbol.raiz);
        if let Some(lugar) = tramos(ui, paleta, &actual, &arbol.raiz, &superiores) {
            *pedido = Some(Pedido::IrA(superiores[lugar].1.clone()));
        }
    });
    ui.add_space(4.0);
}

fn rama(
    ui: &mut egui::Ui,
    paleta: &Paleta,
    servidor: &Destino,
    arbol: &mut Arbol,
    carpeta: &str,
    nivel: usize,
    pedido: &mut Option<Pedido>,
) {
    let nota = |ui: &mut egui::Ui, texto: &str| {
        ui.horizontal(|ui| {
            ui.add_space(sangria(nivel) + 18.0);
            ui.add(egui::Label::new(egui::RichText::new(texto).weak()).wrap());
        });
    };
    let (entradas, fuera) = match arbol.leidas.get(carpeta) {
        None if carpeta.is_empty() => return nota(ui, "Conectando…"),
        None => return nota(ui, "Leyendo…"),
        Some(Err(error)) => return nota(ui, error),
        Some(Ok((entradas, _))) if entradas.is_empty() => return nota(ui, "Vacía"),
        Some(Ok((entradas, fuera))) => (Arc::clone(entradas), *fuera),
    };
    for entrada in entradas.iter() {
        let ruta = remoto::unir(carpeta, &entrada.nombre);
        let abierta = entrada.es_carpeta && arbol.abiertas.contains(&ruta);
        let resp = fila(
            ui,
            paleta,
            (&entrada.nombre, entrada.es_carpeta),
            &ruta,
            nivel,
            abierta,
        );
        let archivo = || Archivo {
            servidor: servidor.clone(),
            ruta: ruta.clone(),
        };
        if resp.double_clicked() && entrada.es_carpeta {
            *pedido = Some(Pedido::IrA(ruta.clone()));
        } else if resp.clicked() {
            if !entrada.es_carpeta {
                *pedido = Some(Pedido::Salida(Salida::VerRemoto(archivo())));
            } else if abierta {
                arbol.abiertas.remove(&ruta);
            } else {
                arbol.abiertas.insert(ruta.clone());
                if !arbol.leidas.contains_key(&ruta) {
                    arbol.pedir(ui.ctx(), servidor, &ruta);
                }
            }
        }
        if abierta {
            rama(ui, paleta, servidor, arbol, &ruta, nivel + 1, pedido);
        }
        if !ui.is_rect_visible(resp.rect) {
            continue;
        }
        botones::menu_de_fila(ui, &resp, sangria(nivel) + 34.0).show(|ui| {
            ui.set_min_width(200.0);
            if entrada.es_carpeta {
                if ui.button("Entrar aquí").clicked() {
                    *pedido = Some(Pedido::IrA(ruta.clone()));
                }
                if ui.button("Subir aquí lo copiado").clicked() {
                    *pedido = Some(Pedido::Subir(ruta.clone()));
                }
            } else {
                if ui.button("Ver y editar").clicked() {
                    *pedido = Some(Pedido::Salida(Salida::VerRemoto(archivo())));
                }
                if ui.button("Descargar").clicked() {
                    *pedido = Some(Pedido::Descargar(archivo()));
                }
            }
            if ui.button("Copiar la ruta").clicked() {
                *pedido = Some(Pedido::Salida(Salida::Copiar(ruta.clone())));
            }
        });
    }
    if fuera > 0 {
        nota(ui, &format!("y {fuera} más"));
    }
}

/// Una fila que se llena de derecha a izquierda.
fn fila_al_final(ui: &mut egui::Ui, dibujar: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), dibujar);
    });
}
