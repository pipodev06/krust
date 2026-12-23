//! Un dato que se busca en otro hilo mientras la ventana sigue respondiendo.

use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui;

pub struct Consulta<T> {
    receptor: Receiver<Option<T>>,
    /// `Some(None)` si falló.
    dato: Option<Option<T>>,
}

impl<T: Send + 'static> Consulta<T> {
    /// Al terminar, redibuja la ventana desde la que se pidió.
    pub fn nueva(ctx: &egui::Context, buscar: impl FnOnce() -> Option<T> + Send + 'static) -> Self {
        let (emisor, receptor) = mpsc::channel();
        let (ctx, ventana) = (ctx.clone(), ctx.viewport_id());
        std::thread::spawn(move || {
            // Si nadie espera ya la respuesta, no importa.
            let _ = emisor.send(buscar());
            ctx.request_repaint_of(ventana);
        });
        Self {
            receptor,
            dato: None,
        }
    }

    /// El dato, si ya llegó.
    pub fn revisar(&mut self) -> Option<&Option<T>> {
        if self.dato.is_none() {
            match self.receptor.try_recv() {
                Ok(dato) => self.dato = Some(dato),
                Err(TryRecvError::Disconnected) => self.dato = Some(None),
                Err(TryRecvError::Empty) => {}
            }
        }
        self.dato.as_ref()
    }

    /// Como `revisar`, pero entrega el dato. Después de darlo, la consulta ya no sirve.
    pub fn tomar(&mut self) -> Option<Option<T>> {
        self.revisar()?;
        self.dato.take()
    }
}
