//! Un panel: un shell con su grilla, su emulador y su estado de vista.

use eframe::egui;

use super::entrada;
use super::vista_terminal::EstadoVista;
use crate::configuracion::{Configuracion, Perfil};
use crate::pty::{EventoPty, SesionPty};
use crate::terminal::grilla::Grilla;
use crate::terminal::parser::{Emulador, Rgb};

const COLUMNAS_INICIALES: usize = 120;
const FILAS_INICIALES: usize = 32;

fn leer_portapapeles() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

pub struct Panel {
    pub grilla: Grilla,
    emulador: Emulador,
    sesion: Option<SesionPty>,
    /// Error al lanzar el shell, para mostrarlo en la barra de estado.
    pub aviso: Option<String>,
    pub vista: EstadoVista,
    /// Perfil con el que se abrió; los paneles nuevos de la misma pestaña lo heredan.
    pub perfil: Perfil,
}

impl Panel {
    pub fn nuevo(contexto: &egui::Context, configuracion: &Configuracion, perfil: Perfil) -> Self {
        let para_redibujar = contexto.clone();
        let resultado = SesionPty::iniciar(
            &perfil.programa,
            &perfil.argumentos,
            &perfil.directorio,
            configuracion.integracion_shell,
            COLUMNAS_INICIALES as u16,
            FILAS_INICIALES as u16,
            move || para_redibujar.request_repaint(),
        );
        let (sesion, aviso) = match resultado {
            Ok(sesion) => (Some(sesion), None),
            Err(error) => (None, Some(error)),
        };
        Self {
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
        }
    }

    /// Vuelca en la grilla lo que el shell ha escrito desde el cuadro anterior.
    /// Devuelve `true` si el shell terminó.
    pub fn leer_salida(&mut self) -> bool {
        let Some(sesion) = &mut self.sesion else {
            return false;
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
                    self.sesion = None;
                    return true;
                }
            }
        }
        false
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

    pub fn redimensionar(&mut self, columnas: usize, filas: usize) {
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

    /// Teclado, copiar y pegar: solo debe llamarse en el panel que tiene el foco.
    pub fn enviar_entrada(&mut self, ctx: &egui::Context) {
        let hay_seleccion = self.grilla.hay_seleccion();
        let cursor_aplicacion = self.grilla.teclas_cursor_aplicacion;
        let ctrl_retroceso = entrada::bytes_ctrl_retroceso(&self.perfil.programa);
        let entrada = ctx.input(|i| {
            entrada::interpretar(&i.events, hay_seleccion, cursor_aplicacion, ctrl_retroceso)
        });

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
            self.vista.actividad = ctx.input(|i| i.time);
            // Al escribir o pegar, la vista vuelve a la pantalla en vivo y se quita la selección.
            self.grilla.ir_al_final();
            self.grilla.limpiar_seleccion();
            if let Some(sesion) = &mut self.sesion {
                sesion.escribir(&bytes);
            }
        }
    }
}
