//! Ventana, dibujo de la grilla y entrada de teclado y ratón.

mod entrada;
mod raton;
mod tema;
mod vista_terminal;

use eframe::egui;

use crate::configuracion::Configuracion;
use crate::pty::{EventoPty, SesionPty};
use crate::terminal::grilla::Grilla;
use crate::terminal::parser::Emulador;

const COLUMNAS_INICIALES: usize = 120;
const FILAS_INICIALES: usize = 32;

fn leer_portapapeles() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

/// Aplicación principal: conecta el shell con la grilla y la ventana.
pub struct AplicacionColmena {
    grilla: Grilla,
    emulador: Emulador,
    sesion: Option<SesionPty>,
    /// Mensaje que se muestra en la barra de estado (error o fin del shell).
    aviso: Option<String>,
    vista: vista_terminal::EstadoVista,
    titulo_aplicado: String,
    tamano_fuente: f32,
}

impl AplicacionColmena {
    pub fn nueva(contexto: &egui::Context) -> Self {
        let (configuracion, mut aviso) = Configuracion::cargar();
        tema::aplicar(contexto, configuracion.tema);
        if let Some(error) = cargar_fuente(contexto, &configuracion.fuente) {
            aviso.get_or_insert(error);
        }

        let para_redibujar = contexto.clone();
        let resultado = SesionPty::iniciar(
            &configuracion.shell,
            COLUMNAS_INICIALES as u16,
            FILAS_INICIALES as u16,
            move || para_redibujar.request_repaint(),
        );
        let sesion = match resultado {
            Ok(sesion) => Some(sesion),
            Err(error) => {
                aviso = Some(error);
                None
            }
        };

        Self {
            tamano_fuente: configuracion.tamano_fuente,
            grilla: Grilla::con_limite(
                COLUMNAS_INICIALES,
                FILAS_INICIALES,
                configuracion.lineas_historial,
            ),
            emulador: Emulador::nuevo(),
            sesion,
            aviso,
            vista: Default::default(),
            titulo_aplicado: String::new(),
        }
    }

    /// Vuelca en la grilla lo que el shell ha escrito desde el cuadro anterior.
    fn leer_salida(&mut self) {
        let Some(sesion) = &mut self.sesion else {
            return;
        };
        while let Ok(evento) = sesion.receptor.try_recv() {
            match evento {
                EventoPty::Datos(bytes) => {
                    self.emulador.procesar(&mut self.grilla, &bytes);
                    let respuestas = self.emulador.tomar_respuestas();
                    if !respuestas.is_empty() {
                        sesion.escribir(&respuestas);
                    }
                }
                EventoPty::Terminado => {
                    self.aviso = Some("El shell terminó. Cierra la ventana para salir.".into());
                    self.sesion = None;
                    return;
                }
            }
        }
    }

    /// El título de la ventana sigue al que pide el programa (OSC 0 y 2).
    fn actualizar_titulo(&mut self, ctx: &egui::Context) {
        if self.grilla.titulo != self.titulo_aplicado {
            self.titulo_aplicado = self.grilla.titulo.clone();
            let titulo = if self.titulo_aplicado.is_empty() {
                "colmena".to_owned()
            } else {
                format!("{} — colmena", self.titulo_aplicado)
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(titulo));
        }
    }

    fn enviar_entrada(&mut self, ctx: &egui::Context) {
        let hay_seleccion = self.grilla.hay_seleccion();
        let cursor_aplicacion = self.grilla.teclas_cursor_aplicacion;
        let entrada =
            ctx.input(|i| entrada::interpretar(&i.events, hay_seleccion, cursor_aplicacion));

        let pagina = self.grilla.filas.saturating_sub(1).max(1) as isize;
        self.grilla.desplazar_vista(entrada.paginas * pagina);

        if entrada.copiar {
            if let Some(texto) = self.grilla.texto_seleccionado() {
                ctx.copy_text(texto);
            }
            self.grilla.limpiar_seleccion();
        }

        let mut bytes = entrada.bytes;
        let con_corchetes = self.grilla.pegado_con_corchetes;
        let mut textos = entrada.pegar;
        if entrada.pegar_del_portapapeles
            && let Some(texto) = leer_portapapeles()
        {
            textos.push(texto);
        }
        for texto in textos {
            bytes.extend(entrada::preparar_pegado(&texto, con_corchetes));
        }

        if !bytes.is_empty() {
            // Al escribir o pegar, la vista vuelve a la pantalla en vivo y se quita la selección.
            self.grilla.ir_al_final();
            self.grilla.limpiar_seleccion();
            if let Some(sesion) = &mut self.sesion {
                sesion.escribir(&bytes);
            }
        }
    }
}

impl eframe::App for AplicacionColmena {
    fn ui(&mut self, ui: &mut egui::Ui, _marco: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let paleta = tema::paleta_actual(&ctx);

        self.leer_salida();
        self.enviar_entrada(&ctx);

        egui::Panel::bottom("barra_estado").show(ui, |ui| {
            ui.horizontal(|ui| {
                let (texto, color) = match &self.aviso {
                    Some(aviso) => (aviso.as_str(), paleta.peligro),
                    None => ("colmena", paleta.texto_tenue),
                };
                ui.label(egui::RichText::new(texto).color(color));
                // Sin controles que puedan tomar el foco: Tab y Enter son del shell.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} × {}",
                            self.grilla.columnas, self.grilla.filas
                        ))
                        .color(paleta.texto_tenue),
                    );
                });
            });
        });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let medidas = vista_terminal::dibujar(
                    ui,
                    &mut self.grilla,
                    paleta,
                    self.tamano_fuente,
                    &mut self.vista,
                );
                let (columnas, filas) = (medidas.columnas, medidas.filas);
                let cambio = columnas > 0
                    && filas > 0
                    && (columnas, filas) != (self.grilla.columnas, self.grilla.filas);
                if cambio {
                    self.grilla.redimensionar(columnas, filas);
                    if let Some(sesion) = &self.sesion {
                        sesion.redimensionar(columnas as u16, filas as u16);
                    }
                }
            });

        // Ratón y rueda que la vista quiere enviar al programa.
        if !self.vista.salida.is_empty() {
            let salida = std::mem::take(&mut self.vista.salida);
            if let Some(sesion) = &mut self.sesion {
                sesion.escribir(&salida);
            }
        }
        self.actualizar_titulo(&ctx);
    }
}

/// Usa la fuente monoespaciada indicada en la configuración en lugar de la de egui.
/// Devuelve un mensaje si no se pudo cargar.
fn cargar_fuente(ctx: &egui::Context, ruta: &str) -> Option<String> {
    let ruta = ruta.trim();
    if ruta.is_empty() {
        return None;
    }
    let bytes = match std::fs::read(ruta) {
        Ok(bytes) => bytes,
        Err(e) => return Some(format!("No se pudo leer la fuente «{ruta}»: {e}")),
    };
    let mut fuentes = egui::FontDefinitions::default();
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
