//! Pestaña «SSH»: las llaves de este equipo, los servidores guardados y qué llaves acepta cada uno.

use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui;
use egui_phosphor::regular as iconos;

use super::arbol_git::hace_desde;
use super::botones::Boton;
use super::consulta::Consulta;
use super::dialogo::Dialogo;
use super::servidores::Orden;
use super::tema::{self, Paleta};
use crate::configuracion::llaves::{self, Autorizada, Inventario, Llave, Pruebas, misma_ruta};
use crate::configuracion::servidores::{Servidor, nombre_de_llave};
use crate::configuracion::{Configuracion, Perfil};

const ANCHO_DE_CAMPO: f32 = 340.0;

/// Lo que se pide fuera de la pestaña.
pub enum Pedido {
    /// Una terminal con ese programa, que se cierra al terminar.
    Terminal(Perfil),
    Conectar(Perfil),
    Servidor(Orden, Option<Perfil>),
    MostrarEnCarpeta(PathBuf),
}

enum Pregunta {
    Crear { nombre: String, con_clave: bool },
    Importar { ruta: String },
    Exportar { llave: PathBuf, carpeta: String },
    QuitarDelEquipo(PathBuf),
    QuitarDelServidor(Box<Servidor>, Autorizada),
}

/// Lo que dejó una tarea: el aviso, y si salió bien.
struct Hecho {
    texto: String,
    bien: bool,
    /// Llave recién creada a la que falta ponerle contraseña.
    falta_clave: Option<PathBuf>,
}

impl Hecho {
    fn de(resultado: Result<String, String>) -> Self {
        let bien = resultado.is_ok();
        Self {
            texto: resultado.unwrap_or_else(|error| error),
            bien,
            falta_clave: None,
        }
    }
}

type Lista = Result<Vec<Autorizada>, String>;

#[derive(Default)]
pub struct Gestor {
    inventario: Option<Inventario>,
    consulta: Option<Consulta<Inventario>>,
    pruebas: Pruebas,
    /// Último cuadro en que se vio: al volver a la pestaña se lee todo otra vez.
    visto: Option<Instant>,
    pregunta: Option<Pregunta>,
    tarea: Option<Consulta<Hecho>>,
    ultimo: Option<Hecho>,
    /// Servidor del que se pidieron las llaves, y su respuesta.
    lista: Option<(Servidor, Option<Lista>)>,
    pidiendo: Option<Consulta<Lista>>,
}

impl Gestor {
    /// Lee de nuevo las llaves y los resultados guardados.
    pub fn actualizar(&mut self, ctx: &egui::Context) {
        self.pruebas = Pruebas::leer();
        self.consulta = Some(Consulta::nueva(ctx, || Some(llaves::inventario())));
    }

    fn recibir(&mut self, ctx: &egui::Context) -> Option<Pedido> {
        const AUSENCIA: std::time::Duration = std::time::Duration::from_millis(1500);
        let volvio = self.visto.is_none_or(|v| v.elapsed() > AUSENCIA);
        self.visto = Some(Instant::now());
        // Quieta, egui no redibuja: sin esto parecería que se salió de la pestaña.
        ctx.request_repaint_after(AUSENCIA / 2);
        if volvio {
            self.actualizar(ctx);
        }
        if let Some(inventario) = self.consulta.as_mut().and_then(Consulta::tomar) {
            self.consulta = None;
            self.inventario = inventario.or(self.inventario.take());
        }
        if let Some(lista) = self.pidiendo.as_mut().and_then(Consulta::tomar) {
            self.pidiendo = None;
            if let Some((_, respuesta)) = &mut self.lista {
                *respuesta = lista;
            }
        }
        let hecho = self.tarea.as_mut().and_then(Consulta::tomar)?;
        self.tarea = None;
        self.actualizar(ctx);
        self.ultimo = hecho;
        let ruta = self.ultimo.as_mut()?.falta_clave.take()?;
        Some(Pedido::Terminal(poner_clave(&ruta)))
    }

    fn hacer(
        &mut self,
        ctx: &egui::Context,
        tarea: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) {
        self.ultimo = None;
        self.tarea = Some(Consulta::nueva(ctx, move || Some(Hecho::de(tarea()))));
    }

    fn pedir_lista(&mut self, ctx: &egui::Context, servidor: &Servidor) {
        self.lista = Some((servidor.clone(), None));
        let servidor = servidor.clone();
        self.pidiendo = Some(Consulta::nueva(ctx, move || {
            Some(llaves::autorizadas(&servidor))
        }));
    }

    pub fn mostrar(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        configuracion: &Configuracion,
    ) -> Option<Pedido> {
        let ctx = ui.ctx().clone();
        let zona = ui.max_rect();
        let mut pedido = self.recibir(&ctx);
        ui.painter().rect_filled(zona, 0.0, ui.visuals().panel_fill);
        let marco = egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 12));
        marco.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading("SSH");
                ui.add_space(8.0);
                if Boton::nuevo(iconos::KEY, "Crear llave")
                    .mostrar(ui)
                    .clicked()
                {
                    self.pregunta = Some(Pregunta::Crear {
                        nombre: String::new(),
                        con_clave: true,
                    });
                }
                if Boton::nuevo(iconos::DOWNLOAD_SIMPLE, "Importar llave")
                    .ayuda("Traer una llave exportada desde otro equipo")
                    .mostrar(ui)
                    .clicked()
                {
                    self.pregunta = Some(Pregunta::Importar {
                        ruta: String::new(),
                    });
                }
                if Boton::nuevo(iconos::PLUS, "Agregar servidor")
                    .mostrar(ui)
                    .clicked()
                {
                    pedido = Some(Pedido::Servidor(Orden::Nuevo, None));
                }
                if Boton::nuevo(iconos::TRAY_ARROW_DOWN, "Importar servidores")
                    .ayuda("Los que tengas en PuTTY o MobaXterm")
                    .mostrar(ui)
                    .clicked()
                {
                    pedido = Some(Pedido::Servidor(Orden::Importar, None));
                }
                if Boton::nuevo(iconos::ARROWS_CLOCKWISE, "Actualizar")
                    .mostrar(ui)
                    .clicked()
                {
                    self.ultimo = None;
                    self.actualizar(&ctx);
                }
            });
            if self.tarea.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Trabajando…");
                });
            } else if let Some(hecho) = &self.ultimo {
                let (icono, color) = if hecho.bien {
                    (iconos::CHECK_CIRCLE, paleta.texto)
                } else {
                    (iconos::WARNING, ui.visuals().warn_fg_color)
                };
                ui.colored_label(color, format!("{icono}  {}", hecho.texto));
            }
            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let elegido = self.contenido(ui, paleta, configuracion);
                    pedido = elegido.or(pedido.take());
                });
        });
        self.preguntar(&ctx, zona, &configuracion.servidores);
        pedido
    }

    fn contenido(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        configuracion: &Configuracion,
    ) -> Option<Pedido> {
        let mut pedido = None;
        let Some(inventario) = self.inventario.take() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Buscando tus llaves…");
            });
            return None;
        };
        ui.strong("Llaves de este equipo");
        estado_del_agente(ui, inventario.agente.as_deref());
        ui.add_space(4.0);
        if inventario.llaves.is_empty() {
            ui.weak("No hay llaves en tu carpeta .ssh. Crea una para entrar sin contraseña.");
        }
        for llave in &inventario.llaves {
            let elegido =
                self.tarjeta_de_llave(ui, paleta, llave, &inventario, &configuracion.servidores);
            pedido = elegido.or(pedido);
        }
        ui.add_space(12.0);
        ui.strong("Servidores");
        ui.add_space(4.0);
        if configuracion.servidores.is_empty() {
            ui.weak("Todavía no guardaste ninguno.");
        }
        for servidor in &configuracion.servidores {
            let elegido = self.tarjeta_de_servidor(ui, paleta, servidor, &inventario);
            pedido = elegido.or(pedido);
        }
        self.inventario = Some(inventario);
        pedido
    }

    fn tarjeta_de_llave(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        llave: &Llave,
        inventario: &Inventario,
        servidores: &[Servidor],
    ) -> Option<Pedido> {
        let mut pedido = None;
        let ctx = ui.ctx().clone();
        let libre = self.tarea.is_none();
        let cargada = inventario
            .agente
            .as_ref()
            .map(|huellas| huellas.contains(&llave.huella.huella));
        tarjeta(ui, paleta, |ui| {
            ui.label(egui::RichText::new(llave.nombre()).strong());
            let salto = egui::Grid::new(("llave", &llave.ruta))
                .num_columns(2)
                .spacing([16.0, 4.0]);
            salto.show(ui, |ui| {
                fila_de_ruta(ui, "Privada", &llave.ruta);
                fila_de_ruta(ui, "Pública", &llave.publica());
                let huella = &llave.huella;
                fila(
                    ui,
                    "Tipo y huella",
                    &format!("{} · {}", huella.tipo, huella.huella),
                );
                ui.weak("Contraseña");
                match llave.con_clave {
                    Some(true) => ui.label("Protegida"),
                    Some(false) => ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!(
                            "{}  No tiene: quien copie el archivo puede usarla",
                            iconos::WARNING
                        ),
                    ),
                    None => ui.label("No se pudo saber"),
                };
                ui.end_row();
                let en_agente = match cargada {
                    Some(true) => "Cargada",
                    Some(false) => "No cargada",
                    None => "El agente está apagado",
                };
                fila(ui, "Agente", en_agente);
                fila(ui, "La usan", &uso(&llave.ruta, inventario, servidores));
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if Boton::nuevo(iconos::COPY, "Copiar pública")
                    .ayuda("La que se pega en un servidor o en GitHub")
                    .mostrar(ui)
                    .clicked()
                {
                    let leida = std::fs::read_to_string(llave.publica());
                    self.ultimo = Some(Hecho::de(match leida {
                        Ok(texto) => {
                            ctx.copy_text(texto.trim().to_owned());
                            Ok("Llave pública copiada.".to_owned())
                        }
                        Err(e) => Err(format!("No se pudo leer la llave pública: {e}")),
                    }));
                }
                if Boton::nuevo(iconos::FOLDER_OPEN, "Abrir carpeta")
                    .mostrar(ui)
                    .clicked()
                {
                    pedido = Some(Pedido::MostrarEnCarpeta(llave.ruta.clone()));
                }
                let clave = if llave.con_clave == Some(false) {
                    "Ponerle contraseña"
                } else {
                    "Cambiar contraseña"
                };
                if Boton::nuevo(iconos::LOCK_KEY, clave)
                    .ayuda("Se escribe en una terminal; Krust no la ve")
                    .mostrar(ui)
                    .clicked()
                {
                    pedido = Some(Pedido::Terminal(poner_clave(&llave.ruta)));
                }
                if let Some(cargada) = cargada {
                    let texto = if cargada {
                        "Quitar del agente"
                    } else {
                        "Cargar en el agente"
                    };
                    let boton = Boton::nuevo(iconos::MEMORY, texto).puede(libre);
                    if boton.mostrar(ui).clicked() {
                        let ruta = llave.ruta.clone();
                        if cargada {
                            self.hacer(&ctx, move || {
                                llaves::descargar(&ruta).map(|()| "Quitada del agente.".to_owned())
                            });
                        } else if llave.con_clave == Some(false) {
                            self.hacer(&ctx, move || {
                                llaves::cargar(&ruta).map(|()| "Cargada en el agente.".to_owned())
                            });
                        } else {
                            pedido = Some(Pedido::Terminal(programa(
                                "Cargar llave",
                                "ssh-add",
                                &[],
                                &ruta,
                            )));
                        }
                    }
                }
                let protegida = llave.con_clave == Some(true);
                if Boton::nuevo(iconos::EXPORT, "Exportar")
                    .ayuda(if protegida {
                        "Copiar las dos partes a otra carpeta; la privada va cifrada"
                    } else {
                        "Primero ponle una contraseña: así la copia va cifrada"
                    })
                    .puede(protegida && libre)
                    .mostrar(ui)
                    .clicked()
                {
                    let carpeta = dirs::document_dir().or_else(dirs::home_dir);
                    self.pregunta = Some(Pregunta::Exportar {
                        llave: llave.ruta.clone(),
                        carpeta: carpeta
                            .map(|c| c.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                    });
                }
                if Boton::nuevo(iconos::TRASH, "Quitar del equipo")
                    .puede(libre)
                    .mostrar(ui)
                    .clicked()
                {
                    self.pregunta = Some(Pregunta::QuitarDelEquipo(llave.ruta.clone()));
                }
            });
        });
        pedido
    }

    fn tarjeta_de_servidor(
        &mut self,
        ui: &mut egui::Ui,
        paleta: &Paleta,
        servidor: &Servidor,
        inventario: &Inventario,
    ) -> Option<Pedido> {
        let mut pedido = None;
        let ctx = ui.ctx().clone();
        let con_llave = !servidor.llave.is_empty();
        tarjeta(ui, paleta, |ui| {
            ui.label(egui::RichText::new(&servidor.nombre).strong());
            let datos = egui::Grid::new(("servidor", &servidor.nombre))
                .num_columns(2)
                .spacing([16.0, 4.0]);
            datos.show(ui, |ui| {
                let puerto = match servidor.puerto {
                    0 => String::new(),
                    otro => format!(", puerto {otro}"),
                };
                fila(ui, "Destino", &format!("{}{puerto}", servidor.destino));
                if !servidor.salto.is_empty() {
                    fila(ui, "Pasa por", &servidor.salto);
                }
                if con_llave {
                    fila_de_ruta(ui, "Llave", Path::new(&servidor.llave));
                    let falta = !Path::new(&servidor.llave).is_file();
                    if falta {
                        ui.label("");
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            format!("{}  Ese archivo ya no existe", iconos::WARNING),
                        );
                        ui.end_row();
                    }
                } else {
                    fila(ui, "Llave", "Entra con contraseña");
                }
                let acceso = match self.pruebas.de(servidor) {
                    None => "Sin probar".to_owned(),
                    Some(p) => {
                        let (icono, texto) = if p.entra {
                            (iconos::CHECK_CIRCLE, "Entra sola")
                        } else {
                            (iconos::X_CIRCLE, "No entra sola")
                        };
                        let cuando = match hace_desde(p.fecha) {
                            ahora if ahora == "ahora" => ahora,
                            otro => format!("hace {otro}"),
                        };
                        format!("{icono}  {texto} · probado {cuando}")
                    }
                };
                fila(ui, "Acceso", &acceso);
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let mut pedir = |orden| {
                    pedido = Some(Pedido::Servidor(orden, Some(servidor.perfil())));
                };
                if Boton::nuevo(iconos::PENCIL_SIMPLE, "Editar")
                    .mostrar(ui)
                    .clicked()
                {
                    pedir(Orden::Editar);
                }
                if Boton::nuevo(iconos::PLUGS_CONNECTED, "Probar acceso")
                    .mostrar(ui)
                    .clicked()
                {
                    pedir(Orden::Probar);
                }
                if con_llave {
                    let texto = format!("Instalar {}", nombre_de_llave(&servidor.llave));
                    if Boton::nuevo(iconos::UPLOAD_SIMPLE, &texto)
                        .ayuda("Copia al servidor solo la parte pública")
                        .mostrar(ui)
                        .clicked()
                    {
                        pedir(Orden::Instalar);
                    }
                }
                if Boton::nuevo(iconos::TRASH, "Quitar de Krust")
                    .ayuda("No cambia nada en el servidor")
                    .mostrar(ui)
                    .clicked()
                {
                    pedir(Orden::Quitar);
                }
                if Boton::nuevo(iconos::TERMINAL_WINDOW, "Conectar")
                    .mostrar(ui)
                    .clicked()
                {
                    pedido = Some(Pedido::Conectar(servidor.perfil()));
                }
                let abierta = self.lista.as_ref().is_some_and(|(s, _)| s == servidor);
                if Boton::nuevo(iconos::LIST_CHECKS, "Llaves que acepta")
                    .ayuda("Las lee del servidor, sin cambiar nada")
                    .marcado(abierta)
                    .mostrar(ui)
                    .clicked()
                {
                    if abierta {
                        self.lista = None;
                        self.pidiendo = None;
                    } else {
                        self.pedir_lista(&ctx, servidor);
                    }
                }
            });
            if let Some(quitar) = self.lista_del_servidor(ui, servidor, inventario) {
                self.pregunta = Some(Pregunta::QuitarDelServidor(
                    Box::new(servidor.clone()),
                    quitar,
                ));
            }
        });
        pedido
    }

    /// Las llaves que acepta el servidor. Devuelve la que se pidió quitar.
    fn lista_del_servidor(
        &self,
        ui: &mut egui::Ui,
        servidor: &Servidor,
        inventario: &Inventario,
    ) -> Option<Autorizada> {
        let (_, respuesta) = self.lista.as_ref().filter(|(s, _)| s == servidor)?;
        ui.add_space(4.0);
        ui.separator();
        let aceptadas = match respuesta {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Preguntando al servidor…");
                });
                return None;
            }
            Some(Err(error)) => {
                ui.colored_label(ui.visuals().warn_fg_color, error);
                ui.weak("Hace falta entrar sin escribir nada: con una llave sin contraseña o cargada en el agente.");
                return None;
            }
            Some(Ok(aceptadas)) => aceptadas,
        };
        if aceptadas.is_empty() {
            ui.weak("No hay ninguna en ~/.ssh/authorized_keys.");
        }
        let mut quitar = None;
        for aceptada in aceptadas {
            let propia = inventario
                .llaves
                .iter()
                .find(|l| l.huella.huella == aceptada.huella.huella);
            ui.horizontal_wrapped(|ui| {
                let boton =
                    Boton::nuevo(iconos::TRASH, "Quitar del servidor").puede(self.tarea.is_none());
                if boton.mostrar(ui).clicked() {
                    quitar = Some(aceptada.clone());
                }
                let nombre = match propia {
                    Some(llave) => format!("{} (de este equipo)", llave.nombre()),
                    None if aceptada.huella.comentario.is_empty() => "Sin nombre".to_owned(),
                    None => aceptada.huella.comentario.clone(),
                };
                ui.label(nombre);
                ui.weak(format!(
                    "{} · {}",
                    aceptada.huella.tipo, aceptada.huella.huella
                ));
            });
        }
        quitar
    }

    fn preguntar(&mut self, ctx: &egui::Context, zona: egui::Rect, servidores: &[Servidor]) {
        let Some(mut pregunta) = self.pregunta.take() else {
            return;
        };
        match pregunta.mostrar(ctx, zona, servidores) {
            None => self.pregunta = Some(pregunta),
            Some(false) => {}
            Some(true) => self.aceptar(ctx, pregunta),
        }
    }

    fn aceptar(&mut self, ctx: &egui::Context, pregunta: Pregunta) {
        match pregunta {
            Pregunta::Crear { nombre, con_clave } => {
                self.ultimo = None;
                self.tarea = Some(Consulta::nueva(ctx, move || {
                    let creada = llaves::crear(nombre.trim());
                    let falta_clave = creada.as_ref().ok().filter(|_| con_clave).cloned();
                    Some(Hecho {
                        falta_clave,
                        ..Hecho::de(creada.map(|r| format!("Llave creada: {}", r.display())))
                    })
                }));
            }
            Pregunta::Importar { ruta } => self.hacer(ctx, move || {
                llaves::importar(Path::new(limpiar_ruta(&ruta)))
                    .map(|r| format!("Llave importada: {}", r.display()))
            }),
            Pregunta::Exportar { llave, carpeta } => self.hacer(ctx, move || {
                llaves::exportar(&llave, Path::new(limpiar_ruta(&carpeta)))
                    .map(|r| format!("Copiada, con su .pub, en {}", r.display()))
            }),
            Pregunta::QuitarDelEquipo(ruta) => self.hacer(ctx, move || {
                llaves::a_la_papelera(&ruta)
                    .map(|()| format!("{} está en la papelera.", ruta.display()))
            }),
            Pregunta::QuitarDelServidor(servidor, llave) => {
                self.lista = None;
                self.pidiendo = None;
                self.hacer(ctx, move || {
                    llaves::quitar_del_servidor(&servidor, &llave).map(|copia| {
                        format!(
                            "{}: llave quitada. La copia anterior quedó en el servidor, en {copia}",
                            servidor.nombre
                        )
                    })
                });
            }
        }
    }
}

impl Pregunta {
    fn mostrar(
        &mut self,
        ctx: &egui::Context,
        zona: egui::Rect,
        servidores: &[Servidor],
    ) -> Option<bool> {
        match self {
            Self::Crear { nombre, con_clave } => {
                let error = llaves::error_de_nombre(nombre.trim());
                let dialogo = Dialogo {
                    titulo: "Crear llave SSH",
                    aceptar: "Crear",
                    listo: error.is_none(),
                    ancho: 420.0,
                    ..Default::default()
                };
                dialogo.mostrar(ctx, zona, |ui| {
                    ui.label("Nombre del archivo");
                    campo_inicial(ui, nombre, "mi_servidor");
                    if let Some(error) = error.filter(|_| !nombre.trim().is_empty()) {
                        ui.colored_label(ui.visuals().warn_fg_color, error);
                    }
                    ui.add_space(4.0);
                    ui.checkbox(con_clave, "Ponerle contraseña al terminar");
                    ui.weak("Será ED25519 y quedará en tu carpeta .ssh.");
                })
            }
            Self::Importar { ruta } => {
                let dialogo = Dialogo {
                    titulo: "Importar llave SSH",
                    aceptar: "Importar",
                    listo: !ruta.trim().is_empty(),
                    ancho: 420.0,
                    ..Default::default()
                };
                dialogo.mostrar(ctx, zona, |ui| {
                    ui.label("Archivo de la llave privada");
                    campo_inicial(ui, ruta, "Ruta completa");
                    ui.weak("Su parte pública (.pub) debe estar al lado. Se copia a tu carpeta .ssh sin reemplazar nada.");
                })
            }
            Self::Exportar { llave, carpeta } => {
                let titulo = format!("Exportar {}", nombre_de_llave(&llave.to_string_lossy()));
                let dialogo = Dialogo {
                    titulo: &titulo,
                    aceptar: "Exportar",
                    listo: !carpeta.trim().is_empty(),
                    ancho: 420.0,
                    ..Default::default()
                };
                dialogo.mostrar(ctx, zona, |ui| {
                    ui.label("Carpeta de destino");
                    campo_inicial(ui, carpeta, "Ruta completa");
                    ui.weak("Se copian la parte pública y la privada, que sigue cifrada con su contraseña. Sin esa contraseña no se puede recuperar.");
                })
            }
            Self::QuitarDelEquipo(ruta) => {
                let titulo = format!("¿Quitar «{}»?", nombre_de_llave(&ruta.to_string_lossy()));
                let dialogo = Dialogo {
                    titulo: &titulo,
                    aceptar: "Mandar a la papelera",
                    peligro: true,
                    intro: false,
                    ancho: 420.0,
                    ..Default::default()
                };
                dialogo.mostrar(ctx, zona, |ui| {
                    ui.label("La llave y su parte pública van a la papelera. Los servidores que la aceptan la seguirán aceptando.");
                    let usan = nombres_que_usan(ruta, servidores);
                    if !usan.is_empty() {
                        let texto = format!("No podrás entrar con ella a: {}", usan.join(", "));
                        ui.colored_label(ui.visuals().warn_fg_color, texto);
                    }
                })
            }
            Self::QuitarDelServidor(servidor, llave) => {
                let titulo = format!("¿Quitar una llave de «{}»?", servidor.nombre);
                let dialogo = Dialogo {
                    titulo: &titulo,
                    aceptar: "Quitar del servidor",
                    peligro: true,
                    intro: false,
                    ancho: 440.0,
                    ..Default::default()
                };
                dialogo.mostrar(ctx, zona, |ui| {
                    let nombre = match llave.huella.comentario.as_str() {
                        "" => "Sin nombre",
                        otro => otro,
                    };
                    ui.strong(nombre);
                    ui.weak(&llave.huella.huella);
                    ui.add_space(4.0);
                    ui.label("Quien use esa llave ya no podrá entrar. Antes, Krust comprueba que se entra con otra y guarda una copia en el servidor. Si después no se puede entrar, lo deshace.");
                })
            }
        }
    }
}

fn campo_inicial(ui: &mut egui::Ui, texto: &mut String, ayuda: &str) {
    let campo = ui.add(
        tema::campo(texto)
            .hint_text(ayuda)
            .desired_width(ANCHO_DE_CAMPO),
    );
    tema::enfocar_al_abrir(ui, &campo, texto);
}

/// «Copiar como ruta» de Windows la pone entre comillas.
fn limpiar_ruta(texto: &str) -> &str {
    texto.trim().trim_matches('"')
}

fn programa(nombre: &str, programa: &str, opciones: &[&str], ruta: &Path) -> Perfil {
    let mut argumentos: Vec<String> = opciones.iter().map(|o| (*o).to_owned()).collect();
    argumentos.push(ruta.to_string_lossy().into_owned());
    Perfil {
        nombre: nombre.to_owned(),
        programa: programa.to_owned(),
        argumentos,
        ..Perfil::default()
    }
}

fn poner_clave(ruta: &Path) -> Perfil {
    programa("Contraseña de la llave", "ssh-keygen", &["-p", "-f"], ruta)
}

fn nombres_que_usan(ruta: &Path, servidores: &[Servidor]) -> Vec<String> {
    servidores
        .iter()
        .filter(|s| !s.llave.is_empty() && misma_ruta(ruta, Path::new(&s.llave)))
        .map(|s| s.nombre.clone())
        .collect()
}

fn uso(ruta: &Path, inventario: &Inventario, servidores: &[Servidor]) -> String {
    let mut usan = nombres_que_usan(ruta, servidores);
    if inventario.de_config.iter().any(|r| misma_ruta(ruta, r)) {
        usan.push("~/.ssh/config".to_owned());
    }
    if usan.is_empty() {
        "Sin uso conocido (quizá GitHub u otro programa)".to_owned()
    } else {
        usan.join(", ")
    }
}

fn estado_del_agente(ui: &mut egui::Ui, agente: Option<&[String]>) {
    match agente {
        Some(cargadas) => {
            ui.weak(match cargadas.len() {
                0 => "Agente de SSH en marcha, sin llaves cargadas.".to_owned(),
                1 => "Agente de SSH en marcha, con 1 llave cargada.".to_owned(),
                n => format!("Agente de SSH en marcha, con {n} llaves cargadas."),
            });
        }
        None => {
            ui.horizontal_wrapped(|ui| {
                ui.weak(
                    "Agente de SSH apagado: una llave con contraseña la pedirá en cada conexión.",
                );
                if cfg!(windows)
                    && Boton::nuevo(iconos::COPY, "Copiar orden para encenderlo")
                        .ayuda("Pégala en una terminal de administrador")
                        .mostrar(ui)
                        .clicked()
                {
                    ui.ctx().copy_text(llaves::ENCENDER_AGENTE.to_owned());
                }
            });
        }
    }
}

fn tarjeta(ui: &mut egui::Ui, paleta: &Paleta, contenido: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, paleta.borde))
        .corner_radius(6.0)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contenido(ui);
        });
    ui.add_space(4.0);
}

fn fila(ui: &mut egui::Ui, nombre: &str, valor: &str) {
    ui.weak(nombre);
    ui.add(egui::Label::new(valor).truncate());
    ui.end_row();
}

/// Ruta completa, con un botón para copiarla.
fn fila_de_ruta(ui: &mut egui::Ui, nombre: &str, ruta: &Path) {
    ui.weak(nombre);
    let texto = ruta.to_string_lossy();
    ui.horizontal(|ui| {
        if ui
            .button(iconos::COPY)
            .on_hover_text("Copiar la ruta")
            .clicked()
        {
            ui.ctx().copy_text(texto.clone().into_owned());
        }
        ui.add(egui::Label::new(egui::RichText::new(texto.as_ref()).monospace()).truncate());
    });
    ui.end_row();
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_sabe_que_servidores_usan_una_llave() {
        let servidor = Servidor {
            nombre: "Casa".to_owned(),
            llave: "/casa/.ssh/k".to_owned(),
            ..Servidor::default()
        };
        let mut inventario = Inventario {
            llaves: Vec::new(),
            agente: None,
            de_config: Vec::new(),
        };
        let servidores = [servidor, Servidor::default()];
        let ruta = Path::new("/casa/.ssh/k");
        assert_eq!(uso(ruta, &inventario, &servidores), "Casa");
        let otra = Path::new("/casa/.ssh/otra");
        assert!(uso(otra, &inventario, &servidores).starts_with("Sin uso conocido"));
        inventario.de_config.push(otra.to_owned());
        assert_eq!(uso(otra, &inventario, &servidores), "~/.ssh/config");
    }

    #[test]
    fn la_ruta_pegada_desde_windows_pierde_las_comillas() {
        assert_eq!(limpiar_ruta(" \"C:\\a b\\k\" "), "C:\\a b\\k");
    }
}
