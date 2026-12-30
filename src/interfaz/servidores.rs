//! Diálogos para agregar, editar y quitar conexiones: servidores SSH, telnet y puertos serie.

use std::path::{Path, PathBuf};

use eframe::egui;
use egui_phosphor::regular as iconos;

use super::ajustes::{
    self, campo_de_retroceso, campos_de_serie, campos_de_telnet, selector_de_color,
};
use super::botones::Boton;
use super::consulta::Consulta;
use super::dialogo;
use super::tema;
use crate::clave;
use crate::configuracion::servidores::{self, PUERTO_SSH, Respuesta, Servidor, TipoDeTunel, Tunel};
use crate::configuracion::{Conexion, Perfil};
use crate::pty::{Acceso, probar_telnet};

const ANCHO: f32 = 260.0;

/// Lo que se pide sobre una conexión desde el panel lateral.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Orden {
    /// Un servidor SSH.
    Nuevo,
    NuevoTelnet,
    NuevoSerie,
    /// Traer las de PuTTY y MobaXterm.
    Importar,
    Editar,
    Duplicar,
    Probar,
    /// Poner su llave en el servidor.
    Instalar,
    /// Poner o cambiar la clave de su llave.
    Clave,
    Quitar,
    /// Pasar un perfil que abre `ssh` a servidor, con llave y prueba de acceso.
    Convertir,
    /// Editarlo en Ajustes.
    EnAjustes,
    /// Que no salga en los menús.
    Ocultar,
    /// Abrir `~/.ssh/config`.
    ConfigSsh,
    /// Verlo en la pestaña de SSH.
    Gestor,
}

pub enum Dialogo {
    Editar(Box<Edicion>),
    /// Telnet o puerto serie, que se guardan como perfiles.
    Conexion(Box<EdicionDeConexion>),
    Quitar(Box<Quitar>),
    Prueba(Box<Prueba>),
}

/// Prueba de acceso a un servidor: mientras se hace y, después, su resultado.
pub struct Prueba {
    servidor: Servidor,
    consulta: Option<Consulta<Respuesta>>,
    respuesta: Respuesta,
}

/// Lo que se va a quitar de la lista, y si se cierran también sus sesiones.
#[derive(Clone, Default)]
pub struct Quitar {
    pub perfil: Perfil,
    /// Está en los servidores y no en los perfiles.
    pub es_servidor: bool,
    pub cerrar_sesiones: bool,
}

pub struct Edicion {
    /// Nombre con el que está guardado; ninguno si es nuevo.
    original: Option<String>,
    servidor: Servidor,
    destino: String,
    con_llave: bool,
    instalar: bool,
    llaves: Vec<PathBuf>,
    /// Nombres de los demás perfiles.
    ocupados: Vec<String>,
    /// Los que ya usan otros servidores.
    grupos: Vec<String>,
    /// Se ven las opciones que no hacen falta para conectarse.
    mas_opciones: bool,
    error: Option<String>,
    /// Perfil que pasa a ser este servidor, y sus argumentos que no se conservan.
    reemplaza: Option<Perfil>,
    sobran: Vec<String>,
}

pub struct EdicionDeConexion {
    /// Como está guardada: el nombre se puede repetir.
    original: Option<Perfil>,
    perfil: Perfil,
    ocupados: Vec<String>,
    puertos: Option<Vec<String>>,
    /// La que se está escribiendo.
    clave: String,
    /// Hay una guardada para `original`, y se conserva si no se escribe otra.
    clave_guardada: bool,
    prueba: Option<Consulta<Respuesta>>,
    probado: Option<Respuesta>,
    /// Con qué servidor, usuario y contraseña se probó: si cambian, el resultado ya no vale.
    probado_con: (String, String),
}

/// Qué hacer con la contraseña de una conexión al guardarla.
pub enum Clave {
    /// La que hubiera, si la había.
    Conservar,
    Nueva(String),
    Olvidar,
}

pub enum Resultado {
    Abierto,
    Cerrar,
    Guardar {
        original: Option<String>,
        servidor: Servidor,
        instalar: bool,
        reemplaza: Option<Perfil>,
    },
    GuardarConexion {
        original: Option<Perfil>,
        perfil: Perfil,
        clave: Clave,
    },
    Quitar(Box<Quitar>),
}

impl Dialogo {
    pub fn conexion(original: Option<Perfil>, perfil: Perfil, ocupados: Vec<String>) -> Self {
        let clave_guardada = original
            .as_ref()
            .filter(|p| p.conexion == Conexion::Telnet)
            .is_some_and(|p| clave::leer(&p.nombre_de_clave()).is_some());
        Self::Conexion(Box::new(EdicionDeConexion {
            clave: String::new(),
            clave_guardada,
            prueba: None,
            probado: None,
            probado_con: Default::default(),
            original,
            perfil,
            ocupados,
            puertos: None,
        }))
    }

    pub fn editar(
        original: Option<String>,
        servidor: Servidor,
        ocupados: Vec<String>,
        grupos: Vec<String>,
    ) -> Self {
        Self::Editar(Box::new(Edicion {
            grupos,
            mas_opciones: usa_mas_opciones(&servidor),
            destino: servidor.destino.clone(),
            con_llave: original.is_none() || !servidor.llave.is_empty(),
            instalar: original.is_none(),
            llaves: servidores::llaves_del_equipo(),
            original,
            servidor,
            ocupados,
            error: None,
            reemplaza: None,
            sobran: Vec::new(),
        }))
    }

    /// Para guardar como servidor lo que hoy abre ese perfil.
    pub fn convertir(perfil: Perfil, ocupados: Vec<String>, grupos: Vec<String>) -> Self {
        let (servidor, sobran) = Servidor::desde_perfil(&perfil);
        Self::Editar(Box::new(Edicion {
            grupos,
            mas_opciones: usa_mas_opciones(&servidor),
            original: None,
            destino: servidor.destino.clone(),
            con_llave: !servidor.llave.is_empty(),
            instalar: false,
            llaves: servidores::llaves_del_equipo(),
            servidor,
            ocupados,
            error: None,
            reemplaza: Some(perfil),
            sobran,
        }))
    }

    pub fn quitar(perfil: Perfil, es_servidor: bool) -> Self {
        Self::Quitar(Box::new(Quitar {
            perfil,
            es_servidor,
            cerrar_sesiones: false,
        }))
    }

    pub fn probar(ctx: &egui::Context, servidor: Servidor) -> Self {
        let probado = servidor.clone();
        Self::Prueba(Box::new(Prueba {
            servidor,
            consulta: Some(Consulta::nueva(ctx, move || Some(probado.probar()))),
            respuesta: Respuesta::default(),
        }))
    }

    /// El servidor recién probado y si se entra sin escribir nada. Se llama aunque no esté a la vista.
    pub fn recoger_prueba(&mut self) -> Option<(Servidor, bool)> {
        let Self::Prueba(prueba) = self else {
            return None;
        };
        let respuesta = prueba.consulta.as_mut()?.tomar()?;
        prueba.consulta = None;
        prueba.respuesta = respuesta.unwrap_or_default();
        Some((prueba.servidor.clone(), prueba.respuesta.0?))
    }

    pub fn mostrar(&mut self, ctx: &egui::Context, zona: egui::Rect) -> Resultado {
        match self {
            Self::Prueba(prueba) => prueba.mostrar(ctx, zona),
            Self::Editar(edicion) => edicion.mostrar(ctx, zona),
            Self::Conexion(edicion) => edicion.mostrar(ctx, zona),
            Self::Quitar(que) => match confirmar_quitar(ctx, zona, que) {
                None => Resultado::Abierto,
                Some(false) => Resultado::Cerrar,
                Some(true) => Resultado::Quitar(std::mem::take(que)),
            },
        }
    }
}

/// Tiene algo que solo se ve en «Más opciones».
fn usa_mas_opciones(servidor: &Servidor) -> bool {
    !servidor.salto.is_empty()
        || !servidor.comando.is_empty()
        || !servidor.tuneles.is_empty()
        || servidor.comprimir
}

fn confirmar_quitar(ctx: &egui::Context, zona: egui::Rect, que: &mut Quitar) -> Option<bool> {
    let titulo = format!("¿Quitar «{}»?", que.perfil.nombre);
    let dialogo = dialogo::Dialogo {
        titulo: &titulo,
        aceptar: "Quitar",
        peligro: true,
        ..Default::default()
    };
    dialogo.mostrar(ctx, zona, |ui| {
        ui.label(if que.perfil.es_remoto() {
            "Sale de la lista. En el otro equipo no cambia nada."
        } else {
            "Sale de la lista. El programa no se desinstala."
        });
        let texto = match super::panel::sesiones_de(&que.perfil) {
            0 => return,
            1 => "Cerrar también su sesión abierta".to_owned(),
            n => format!("Cerrar también sus {n} sesiones abiertas"),
        };
        ui.add_space(4.0);
        ui.checkbox(&mut que.cerrar_sesiones, texto);
    })
}

impl Prueba {
    fn mostrar(&mut self, ctx: &egui::Context, zona: egui::Rect) -> Resultado {
        let paleta = tema::paleta_actual(ctx);
        let probando = self.consulta.is_some();
        let (titulo, icono, color) = match self.respuesta.0 {
            _ if probando => ("Probando la conexión", "", paleta.texto),
            Some(true) => ("Conexión exitosa", iconos::CHECK_CIRCLE, paleta.exito),
            Some(false) => ("Pide contraseña", iconos::WARNING, paleta.advertencia),
            None => ("No se pudo conectar", iconos::X_CIRCLE, paleta.peligro),
        };
        let cerrar = dialogo::marco(ctx, zona, "prueba_ssh", titulo, 360.0, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if probando {
                    ui.spinner();
                    let texto = format!("Entrando a «{}»…", self.servidor.nombre);
                    ui.add(egui::Label::new(texto).wrap());
                } else {
                    ui.label(
                        egui::RichText::new(icono)
                            .size(22.0 * tema::escala(ui))
                            .color(color),
                    );
                    ui.add(egui::Label::new(&self.respuesta.1).wrap());
                }
            });
            dialogo::botones(ui, |ui| {
                let boton = if probando {
                    ui.button("Cancelar")
                } else {
                    dialogo::boton_principal(ui, "Aceptar", false, true)
                };
                dialogo::enfocar_boton(&boton);
                boton.clicked()
            })
        });
        let teclas = ctx.input_mut(|i| {
            let intro = i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
            i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) || (intro && !probando)
        });
        if cerrar || teclas {
            Resultado::Cerrar
        } else {
            Resultado::Abierto
        }
    }
}

impl EdicionDeConexion {
    fn mostrar(&mut self, ctx: &egui::Context, zona: egui::Rect) -> Resultado {
        let telnet = self.perfil.conexion == Conexion::Telnet;
        let mut leido = self.perfil.clone();
        leido.destino = leido.destino.trim().to_owned();
        leido.nombre = leido.nombre.trim().to_owned();
        leido.usuario = leido.usuario.trim().to_owned();
        if leido.nombre.is_empty() {
            leido.nombre.clone_from(&leido.destino);
        }
        if let Some(respuesta) = self.prueba.as_mut().and_then(Consulta::tomar) {
            self.prueba = None;
            self.probado = respuesta;
        }
        let repetido = self
            .ocupados
            .iter()
            .any(|n| n.to_lowercase() == leido.nombre.to_lowercase());
        let dialogo = dialogo::Dialogo {
            titulo: match (self.original.is_none(), telnet) {
                (true, true) => "Nueva conexión telnet",
                (true, false) => "Nuevo puerto serie",
                (false, true) => "Editar conexión telnet",
                (false, false) => "Editar puerto serie",
            },
            clave: "conexion",
            aceptar: "Guardar",
            listo: !leido.destino.is_empty() && !repetido,
            ancho: 500.0,
            ..Default::default()
        };
        let decision = dialogo.mostrar(ctx, zona, |ui| {
            ui.add_space(4.0);
            egui::Grid::new("conexion")
                .num_columns(2)
                .spacing([16.0, 10.0])
                .show(ui, |ui| {
                    if telnet {
                        campos_de_telnet(ui, &mut self.perfil, true);
                        self.campos_de_acceso(ui, &leido);
                        campo_de_retroceso(ui, &mut self.perfil);
                    } else {
                        let clave = egui::Id::unique("conexion_serie");
                        campos_de_serie(ui, clave, &mut self.perfil, &mut self.puertos);
                    }
                    tema::etiqueta_de_fila(ui, "Nombre");
                    ui.vertical(|ui| {
                        campo_de_nombre(ui, &mut self.perfil.nombre, ajustes::ANCHO, repetido)
                    });
                    ui.end_row();
                    ui.label("Color de pestaña");
                    let base = tema::paleta_actual(ui.ctx()).peligro;
                    selector_de_color(ui, &mut self.perfil.color, base);
                    ui.end_row();
                });
        });
        match decision {
            None => Resultado::Abierto,
            Some(false) => Resultado::Cerrar,
            Some(true) => Resultado::GuardarConexion {
                original: self.original.clone(),
                perfil: leido,
                clave: if !self.clave.is_empty() {
                    Clave::Nueva(std::mem::take(&mut self.clave))
                } else if self.clave_guardada || self.original.is_none() {
                    Clave::Conservar
                } else {
                    Clave::Olvidar
                },
            },
        }
    }

    /// Contraseña opcional, y un botón para saber si el equipo la pide.
    fn campos_de_acceso(&mut self, ui: &mut egui::Ui, leido: &Perfil) {
        tema::etiqueta_de_fila(ui, "Contraseña");
        ui.vertical(|ui| {
            if !clave::SE_PUEDE {
                ui.weak("La pide el equipo al conectar. Aquí Krust no la guarda.");
                return;
            }
            ui.horizontal(|ui| {
                let quitar = if self.clave_guardada { 90.0 } else { 0.0 };
                ui.add(
                    tema::campo(&mut self.clave)
                        .password(true)
                        .hint_text(if self.clave_guardada {
                            "Guardada: escribe otra para cambiarla"
                        } else {
                            "Opcional"
                        })
                        .desired_width(ajustes::ANCHO - quitar),
                );
                if self.clave_guardada && ui.button("Olvidar").clicked() {
                    self.clave_guardada = false;
                }
            });
            ui.weak("La guarda Windows, cifrada con tu cuenta. No sale de este equipo salvo para entrar.");
        });
        ui.end_row();

        ui.label("");
        ui.vertical(|ui| {
            let actual = (leido.nombre_de_clave(), self.clave.clone());
            if actual != self.probado_con {
                self.prueba = None;
                self.probado = None;
            }
            let libre = self.prueba.is_none() && !leido.destino.is_empty();
            let boton = Boton::nuevo(iconos::PLUGS_CONNECTED, "Probar conexión")
                .ayuda("Dice si el equipo pide usuario o contraseña")
                .puede(libre);
            if boton.mostrar(ui).clicked() {
                let clave = if !self.clave.is_empty() {
                    Some(self.clave.clone())
                } else if self.clave_guardada {
                    let original = self.original.as_ref();
                    original.and_then(|p| clave::leer(&p.nombre_de_clave()))
                } else {
                    None
                };
                let acceso = Acceso::nuevo(&leido.usuario, clave);
                let (destino, puerto) = (leido.destino.clone(), leido.puerto_telnet());
                self.probado = None;
                self.probado_con = actual;
                self.prueba = Some(Consulta::nueva(ui.ctx(), move || {
                    Some(probar_telnet(&destino, puerto, acceso))
                }));
            }
            let paleta = tema::paleta_actual(ui.ctx());
            if self.prueba.is_some() {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.0));
                    ui.label("Probando…");
                });
            } else if let Some((entra, texto)) = &self.probado {
                let (icono, color) = match entra {
                    Some(true) => (iconos::CHECK_CIRCLE, paleta.exito),
                    Some(false) => (iconos::WARNING, paleta.advertencia),
                    None => (iconos::X_CIRCLE, paleta.peligro),
                };
                ui.colored_label(color, format!("{icono}  {texto}"));
            }
        });
        ui.end_row();
    }
}

fn campo_de_nombre(ui: &mut egui::Ui, nombre: &mut String, ancho: f32, repetido: bool) {
    ui.add(
        tema::campo(nombre)
            .hint_text("El del destino, si lo dejas vacío")
            .desired_width(ancho),
    );
    if repetido {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "Ya hay un perfil con ese nombre.",
        );
    }
}

const TUNELES: [(TipoDeTunel, &str, &str); 3] = [
    (
        TipoDeTunel::Local,
        "Local",
        "Este puerto de tu equipo lleva a un puerto que ve el servidor",
    ),
    (
        TipoDeTunel::Remoto,
        "Remoto",
        "Este puerto del servidor lleva a un puerto que ve tu equipo",
    ),
    (
        TipoDeTunel::Socks,
        "SOCKS",
        "Un proxy en este puerto de tu equipo, que sale por el servidor",
    ),
];

/// Una fila por túnel. `true` si se pidió quitarlo.
fn campos_de_tunel(ui: &mut egui::Ui, indice: usize, tunel: &mut Tunel) -> bool {
    ui.horizontal(|ui| {
        let actual = TUNELES.iter().find(|(tipo, ..)| *tipo == tunel.tipo);
        let (_, nombre, ayuda) = actual.unwrap_or(&TUNELES[0]);
        egui::ComboBox::from_id_salt(("tunel", indice))
            .selected_text(*nombre)
            .width(76.0)
            .show_ui(ui, |ui| {
                for (tipo, nombre, ayuda) in TUNELES {
                    ui.selectable_value(&mut tunel.tipo, tipo, nombre)
                        .on_hover_text(ayuda);
                }
            })
            .response
            .on_hover_text(*ayuda);
        ui.add(egui::DragValue::new(&mut tunel.puerto).range(1..=u16::MAX))
            .on_hover_text("Puerto que se abre");
        if tunel.tipo != TipoDeTunel::Socks {
            ui.label(iconos::ARROW_RIGHT);
            ui.add(
                tema::campo(&mut tunel.destino)
                    .hint_text("localhost:5432")
                    .desired_width(110.0),
            )
            .on_hover_text("A dónde lleva: servidor:puerto");
        }
        let quitar = ui.button(iconos::X).on_hover_text("Quitar el túnel");
        quitar.clicked()
    })
    .inner
}

impl Edicion {
    fn mostrar(&mut self, ctx: &egui::Context, zona: egui::Rect) -> Resultado {
        let mut leido = self.servidor.clone();
        leido.poner_destino(&self.destino);
        leido.nombre = leido.nombre.trim().to_owned();
        if leido.nombre.is_empty() {
            leido.nombre.clone_from(&leido.destino);
        }
        for texto in [&mut leido.grupo, &mut leido.salto, &mut leido.comando] {
            *texto = texto.trim().to_owned();
        }
        for tunel in &mut leido.tuneles {
            tunel.destino = match tunel.tipo {
                TipoDeTunel::Socks => String::new(),
                _ => tunel.destino.trim().to_owned(),
            };
        }
        let error_de_destino = leido.error_de_destino();
        let error_de_opciones = leido.error_de_opciones();
        let repetido = self
            .ocupados
            .iter()
            .any(|n| n.to_lowercase() == leido.nombre.to_lowercase());
        let nuevo = self.original.is_none();
        let instalar = self.con_llave && self.instalar;
        let dialogo = dialogo::Dialogo {
            titulo: if self.reemplaza.is_some() {
                "Convertir en servidor SSH"
            } else if nuevo {
                "Nuevo servidor SSH"
            } else {
                "Editar servidor SSH"
            },
            clave: "servidor",
            aceptar: if instalar {
                "Guardar y conectar"
            } else {
                "Guardar"
            },
            listo: error_de_destino.is_none() && error_de_opciones.is_none() && !repetido,
            ancho: 470.0,
            ..Default::default()
        };
        let decision = dialogo.mostrar(ctx, zona, |ui| {
            ui.add_space(4.0);
            // Deja sitio para el título y los botones en una ventana baja.
            egui::ScrollArea::vertical()
                .max_height((zona.height() - 180.0).max(120.0))
                .show(ui, |ui| {
                    egui::Grid::new("servidor_ssh")
                        .num_columns(2)
                        .spacing([16.0, 10.0])
                        .show(ui, |ui| self.campos(ui, error_de_destino, repetido));
                });
            if let Some(error) = error_de_opciones {
                ui.add_space(4.0);
                ui.colored_label(ui.visuals().warn_fg_color, error);
            }
            if !self.sobran.is_empty() {
                ui.add_space(4.0);
                let texto = format!("No se conservará: {}", self.sobran.join(" "));
                ui.colored_label(ui.visuals().warn_fg_color, texto);
            }
            if let Some(perfil) = self.reemplaza.as_ref().filter(|p| !p.directorio.is_empty()) {
                let texto = format!("No se conservará su carpeta: {}", perfil.directorio);
                ui.colored_label(ui.visuals().warn_fg_color, texto);
            }
            if let Some(error) = &self.error {
                ui.add_space(4.0);
                ui.colored_label(ui.visuals().error_fg_color, error.as_str());
            }
        });
        match decision {
            None => return Resultado::Abierto,
            Some(false) => return Resultado::Cerrar,
            Some(true) => {}
        }
        if !self.con_llave {
            leido.llave = String::new();
        } else if self.usa_la_de_krust() {
            match servidores::crear_llave() {
                Ok(ruta) => leido.llave = ruta.to_string_lossy().into_owned(),
                Err(error) => {
                    self.error = Some(error);
                    return Resultado::Abierto;
                }
            }
        }
        Resultado::Guardar {
            original: self.original.clone(),
            servidor: leido,
            instalar,
            reemplaza: self.reemplaza.clone(),
        }
    }

    fn campos(&mut self, ui: &mut egui::Ui, error_de_destino: Option<&str>, repetido: bool) {
        tema::etiqueta_de_fila(ui, "Servidor");
        ui.vertical(|ui| {
            let campo = ui.add(
                tema::campo(&mut self.destino)
                    .hint_text("usuario@192.168.1.10")
                    .desired_width(ANCHO),
            );
            tema::enfocar_al_abrir(ui, &campo, &self.destino);
            if campo.changed() {
                // El puerto escrito aquí se ve en su campo.
                let mut leido = self.servidor.clone();
                leido.poner_destino(&self.destino);
                self.servidor.puerto = leido.puerto;
            }
            if let Some(error) = error_de_destino.filter(|_| !self.destino.trim().is_empty()) {
                ui.colored_label(ui.visuals().warn_fg_color, error);
            } else if !self.destino.trim().is_empty() && !self.destino.contains('@') {
                ui.weak("Sin usuario se usa el de este equipo.");
            }
        });
        ui.end_row();

        tema::etiqueta_de_fila(ui, "Nombre");
        ui.vertical(|ui| campo_de_nombre(ui, &mut self.servidor.nombre, ANCHO, repetido));
        ui.end_row();

        ui.label("Puerto");
        let mut puerto = match self.servidor.puerto {
            0 => PUERTO_SSH,
            otro => otro,
        };
        if ui
            .add(egui::DragValue::new(&mut puerto).range(1..=u16::MAX))
            .changed()
        {
            self.servidor.puerto = puerto;
        }
        ui.end_row();

        tema::etiqueta_de_fila(ui, "Entrar con");
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.con_llave, true, "Llave");
                ui.selectable_value(&mut self.con_llave, false, "Contraseña");
            });
            if !self.con_llave {
                ui.weak("La pide al conectar. Krust no la guarda.");
                return;
            }
            self.elegir_llave(ui);
            ui.weak("Al servidor solo se copia la parte pública (.pub).");
            ui.checkbox(&mut self.instalar, "Instalarla ahora en el servidor");
            if self.instalar {
                ui.weak("Pide la contraseña una última vez. Para Linux y macOS.");
            }
        });
        ui.end_row();

        ui.label("Color de pestaña");
        let base = tema::paleta_actual(ui.ctx()).peligro;
        selector_de_color(ui, &mut self.servidor.color, base);
        ui.end_row();

        tema::etiqueta_de_fila(ui, "Grupo");
        self.elegir_grupo(ui);
        ui.end_row();

        ui.label("");
        let icono = if self.mas_opciones {
            iconos::CARET_DOWN
        } else {
            iconos::CARET_RIGHT
        };
        if ui.button(format!("{icono}  Más opciones")).clicked() {
            self.mas_opciones = !self.mas_opciones;
        }
        ui.end_row();
        if self.mas_opciones {
            self.campos_de_mas_opciones(ui);
        }
    }

    fn elegir_grupo(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let grupo = &mut self.servidor.grupo;
            ui.add(
                tema::campo(grupo)
                    .hint_text("Sin grupo")
                    .desired_width(ANCHO - 36.0),
            );
            if self.grupos.is_empty() {
                return;
            }
            ui.menu_button(iconos::CARET_DOWN, |ui| {
                for otro in &self.grupos {
                    if ui.button(otro).clicked() {
                        grupo.clone_from(otro);
                    }
                }
            })
            .response
            .on_hover_text("Grupos que ya usas");
        });
    }

    fn campos_de_mas_opciones(&mut self, ui: &mut egui::Ui) {
        let servidor = &mut self.servidor;
        tema::etiqueta_de_fila(ui, "Pasar por");
        ui.vertical(|ui| {
            ui.add(
                tema::campo(&mut servidor.salto)
                    .hint_text("usuario@servidor:22")
                    .desired_width(ANCHO),
            );
            ui.weak("Servidor de salto, si a este no se llega directo.");
        });
        ui.end_row();

        tema::etiqueta_de_fila(ui, "Al entrar");
        ui.vertical(|ui| {
            ui.add(
                tema::campo(&mut servidor.comando)
                    .hint_text("cd /srv/app && git status")
                    .desired_width(ANCHO),
            );
            ui.weak("Se ejecuta y queda la terminal. Para Linux y macOS.");
        });
        ui.end_row();

        tema::etiqueta_de_fila(ui, "Conexión");
        ui.vertical(|ui| {
            ui.checkbox(&mut servidor.mantener_viva, "Mantenerla viva")
                .on_hover_text(
                    "Avisa al servidor cada 30 segundos, para que no corte por inactividad",
                );
            ui.checkbox(&mut servidor.comprimir, "Comprimir")
                .on_hover_text("Ayuda en una conexión lenta; en una rápida la frena");
        });
        ui.end_row();

        tema::etiqueta_de_fila(ui, "Túneles");
        ui.vertical(|ui| {
            let mut quitar = None;
            for (indice, tunel) in servidor.tuneles.iter_mut().enumerate() {
                if campos_de_tunel(ui, indice, tunel) {
                    quitar = Some(indice);
                }
            }
            if let Some(indice) = quitar {
                servidor.tuneles.remove(indice);
            }
            if ui
                .button(format!("{}  Agregar túnel", iconos::PLUS))
                .clicked()
            {
                servidor.tuneles.push(Tunel {
                    puerto: 8080,
                    destino: "localhost:80".to_owned(),
                    ..Tunel::default()
                });
            }
            ui.weak("Se abren con la sesión y se cierran con ella.");
        });
        ui.end_row();
    }

    fn usa_la_de_krust(&self) -> bool {
        self.servidor.llave.is_empty()
            || servidores::llave_de_krust().is_some_and(|r| r == Path::new(&self.servidor.llave))
    }

    fn elegir_llave(&mut self, ui: &mut egui::Ui) {
        let nombre_de = |ruta: &Path| {
            ruta.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        const DE_KRUST: &str = "La de Krust (recomendada)";
        let actual = if self.usa_la_de_krust() {
            DE_KRUST.to_owned()
        } else {
            nombre_de(Path::new(&self.servidor.llave))
        };
        let de_krust = servidores::llave_de_krust();
        egui::ComboBox::from_id_salt("llave_ssh")
            .selected_text(actual)
            .width(ANCHO)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(self.usa_la_de_krust(), DE_KRUST)
                    .on_hover_text("Se crea sola la primera vez")
                    .clicked()
                {
                    self.servidor.llave = String::new();
                }
                for ruta in self.llaves.iter().filter(|r| de_krust.as_ref() != Some(r)) {
                    let texto = ruta.to_string_lossy();
                    if ui
                        .selectable_label(self.servidor.llave == texto, nombre_de(ruta))
                        .clicked()
                    {
                        self.servidor.llave = texto.into_owned();
                    }
                }
            });
    }
}
