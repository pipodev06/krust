//! Envío de imágenes y archivos al servidor de una terminal SSH: la pregunta, el avance y la ruta.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use eframe::egui;

use super::consulta::Consulta;
use super::dialogo::Dialogo;
use super::monitor::en_bytes;
use crate::configuracion::envio::{Avance, Destino};

const MAX_ARCHIVOS: usize = 20;
const MAX_BYTES: u64 = 100 * 1024 * 1024;
const CADA: Duration = Duration::from_millis(250);

/// Los tamaños de siempre, y en KB lo que en MB saldría como cero.
fn peso(bytes: u64) -> String {
    match bytes {
        0..104_858 => format!("{} KB", bytes.div_ceil(1024)),
        _ => en_bytes(bytes),
    }
}

/// Servidores a los que ya se aceptó enviar desde que se abrió Krust.
static ACEPTADOS: Mutex<Option<HashSet<Destino>>> = Mutex::new(None);

pub struct Envio {
    pub destino: Destino,
    archivos: Vec<(PathBuf, u64)>,
    avance: Arc<Avance>,
    /// Sin ella, falta que el usuario lo acepte.
    en_curso: Option<Consulta<Result<String, String>>>,
}

pub enum Estado {
    /// Lo que se puede contar mientras tanto.
    Enviando(String),
    /// Las rutas en el servidor, o por qué no.
    Terminado(Result<String, String>),
}

impl Envio {
    /// Si a ese servidor ya se le envió algo, empieza sin preguntar.
    pub fn nuevo(
        ctx: &egui::Context,
        destino: Destino,
        rutas: Vec<PathBuf>,
    ) -> Result<Self, String> {
        if rutas.len() > MAX_ARCHIVOS {
            return Err(format!(
                "No se envió: el máximo es {MAX_ARCHIVOS} archivos a la vez."
            ));
        }
        let mut archivos = Vec::new();
        for ruta in rutas {
            let datos = std::fs::metadata(&ruta)
                .map_err(|e| format!("No se pudo leer {}: {e}", ruta.display()))?;
            if !datos.is_file() {
                return Err("No se envió: solo se pueden enviar archivos, no carpetas.".to_owned());
            }
            archivos.push((ruta, datos.len()));
        }
        let mut envio = Self {
            destino,
            archivos,
            avance: Arc::default(),
            en_curso: None,
        };
        if envio.total() > MAX_BYTES {
            return Err(format!(
                "No se envió: son {} y el máximo es {}.",
                en_bytes(envio.total()),
                en_bytes(MAX_BYTES)
            ));
        }
        let aceptados = ACEPTADOS.lock().unwrap_or_else(PoisonError::into_inner);
        if aceptados
            .as_ref()
            .is_some_and(|a| a.contains(&envio.destino))
        {
            envio.empezar(ctx);
        }
        Ok(envio)
    }

    pub fn por_confirmar(&self) -> bool {
        self.en_curso.is_none()
    }

    fn total(&self) -> u64 {
        self.archivos.iter().map(|(_, bytes)| bytes).sum()
    }

    fn que(&self) -> String {
        match self.archivos.as_slice() {
            [(ruta, _)] => ruta
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            varios => format!("{} archivos", varios.len()),
        }
    }

    fn empezar(&mut self, ctx: &egui::Context) {
        let destino = self.destino.clone();
        let avance = Arc::clone(&self.avance);
        let rutas: Vec<PathBuf> = self.archivos.iter().map(|(r, _)| r.clone()).collect();
        self.en_curso = Some(Consulta::nueva(ctx, move || {
            let enviados: Result<Vec<String>, String> =
                rutas.iter().map(|r| destino.enviar(r, &avance)).collect();
            Some(enviados.map(|r| r.join(" ")))
        }));
    }

    /// `Some(true)` si se aceptó y ya empezó, `Some(false)` si se canceló.
    pub fn preguntar(&mut self, ctx: &egui::Context, zona: egui::Rect) -> Option<bool> {
        let titulo = format!("¿Enviar a «{}»?", self.destino.destino);
        let dialogo = Dialogo {
            titulo: &titulo,
            clave: "enviar",
            aceptar: "Enviar",
            ancho: 440.0,
            ..Dialogo::default()
        };
        let decision = dialogo.mostrar(ctx, zona, |ui| {
            let alto = (zona.height() - 220.0).clamp(48.0, 200.0);
            egui::ScrollArea::vertical()
                .max_height(alto)
                .show(ui, |ui| {
                    for (ruta, bytes) in &self.archivos {
                        let nombre = ruta.file_name().unwrap_or_default().to_string_lossy();
                        ui.add(egui::Label::new(format!("{nombre}  ({})", peso(*bytes))).wrap())
                            .on_hover_text(ruta.to_string_lossy());
                    }
                });
            ui.add_space(8.0);
            ui.weak(
                "Se copia en ~/.cache/krust, donde solo lo ve tu usuario, y su ruta se escribe en \
                 la terminal. Las copias de más de 7 días se borran en un envío posterior.",
            );
            ui.weak("No se volverá a preguntar para este servidor hasta cerrar Krust.");
        })?;
        if decision {
            ACEPTADOS
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_or_insert_default()
                .insert(self.destino.clone());
            self.empezar(ctx);
        }
        Some(decision)
    }

    /// `None` si aún no se aceptó.
    pub fn revisar(&mut self, ctx: &egui::Context) -> Option<Estado> {
        if let Some(resultado) = self.en_curso.as_mut()?.tomar() {
            let fallo = || Err("El envío se interrumpió.".to_owned());
            return Some(Estado::Terminado(resultado.unwrap_or_else(fallo)));
        }
        ctx.request_repaint_after(CADA);
        let enviados = self.avance.enviados.load(Ordering::Relaxed);
        let parte = (enviados * 100).checked_div(self.total()).unwrap_or(0);
        Some(Estado::Enviando(format!(
            "Enviando {} a {}… {} %",
            self.que(),
            self.destino.destino,
            parte.min(99)
        )))
    }
}

/// Al cerrar la terminal se deja de enviar, y el servidor borra lo que llegó a medias.
impl Drop for Envio {
    fn drop(&mut self) {
        self.avance.cancelado.store(true, Ordering::Relaxed);
    }
}
