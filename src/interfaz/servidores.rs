//! Diálogos para agregar, editar y quitar conexiones: servidores SSH, telnet y puertos serie.

use std::path::{Path, PathBuf};

use eframe::egui;

use super::ajustes::{self, campos_de_serie, campos_de_telnet, selector_de_color};
use super::consulta::Consulta;
use super::dialogo;
use super::tema;
use crate::configuracion::servidores::{self, PUERTO_SSH, Respuesta, Servidor};
use crate::configuracion::{Conexion, Perfil};

const ANCHO: f32 = 260.0;

/// Lo que se pide sobre una conexión desde el panel lateral.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Orden {
    /// Un servidor SSH.
    Nuevo,
    NuevoTelnet,
    NuevoSerie,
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
    },
    Quitar(Box<Quitar>),
}

impl Dialogo {
    pub fn conexion(original: Option<Perfil>, perfil: Perfil, ocupados: Vec<String>) -> Self {
        Self::Conexion(Box::new(EdicionDeConexion {
            original,
            perfil,
            ocupados,
            puertos: None,
        }))
    }

    pub fn editar(original: Option<String>, servidor: Servidor, ocupados: Vec<String>) -> Self {
        Self::Editar(Box::new(Edicion {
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
    pub fn convertir(perfil: Perfil, ocupados: Vec<String>) -> Self {
        let (servidor, sobran) = Servidor::desde_perfil(&perfil);
        Self::Editar(Box::new(Edicion {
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
        use egui_phosphor::regular as iconos;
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
        if leido.nombre.is_empty() {
            leido.nombre.clone_from(&leido.destino);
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
            },
        }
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

impl Edicion {
    fn mostrar(&mut self, ctx: &egui::Context, zona: egui::Rect) -> Resultado {
        let mut leido = self.servidor.clone();
        leido.poner_destino(&self.destino);
        leido.nombre = leido.nombre.trim().to_owned();
        if leido.nombre.is_empty() {
            leido.nombre.clone_from(&leido.destino);
        }
        let error_de_destino = leido.error_de_destino();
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
            listo: error_de_destino.is_none() && !repetido,
            ancho: 420.0,
            ..Default::default()
        };
        let decision = dialogo.mostrar(ctx, zona, |ui| {
            ui.add_space(4.0);
            egui::Grid::new("servidor_ssh")
                .num_columns(2)
                .spacing([16.0, 10.0])
                .show(ui, |ui| self.campos(ui, error_de_destino, repetido));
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
