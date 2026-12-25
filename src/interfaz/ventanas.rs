//! Las ventanas de Krust: la principal y las que se separan de ella. Aquí se mueven las pestañas
//! de una a otra, se comparte la configuración y se guarda la sesión de todas.
//!
//! La principal es la única que no puede desaparecer mientras Krust siga abierto (así funciona
//! eframe): al cerrarla con otras abiertas, toma el contenido y el lugar de una de ellas.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{ViewportCommand, ViewportId, ViewportInfo};

use super::avisos;
use super::raton;
use super::{AplicacionKrust, Inicio, PAUSA_DE_GUARDADO, Traslado};
use crate::actualizaciones::{self, Estado, Version};
use crate::sesion::{Guardian, PestanaGuardada, Sesion, Ventana};

/// Al cerrar las ventanas una tras otra, las cerradas hace menos de esto también se recuperan.
const CIERRE_SEGUIDO: Duration = Duration::from_secs(30);

/// Alto de la franja superior de una ventana donde se puede soltar una pestaña para unirla.
const ALTO_DE_BARRA: f32 = 44.0;

/// Pestaña que el usuario quiere sacar de su ventana.
pub(super) struct Mudanza {
    pub pestana: usize,
    /// Dónde la soltó, en píxeles de la pantalla. Sin arrastre no hay lugar.
    pub lugar: Option<egui::Pos2>,
}

struct Separada {
    id: ViewportId,
    aplicacion: Arc<Mutex<AplicacionKrust>>,
    /// Con qué se crea la ventana. No cambia: después la mueve el usuario.
    inicial: egui::ViewportBuilder,
}

impl Separada {
    fn abrir(&self) -> MutexGuard<'_, AplicacionKrust> {
        self.aplicacion
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Lo común a todas las ventanas de Krust.
pub fn base_de_ventana() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title("Krust")
        .with_icon(egui::IconData {
            rgba: include_bytes!("../../recursos/icono/ventana_256.rgba").to_vec(),
            width: 256,
            height: 256,
        })
        .with_min_inner_size([480.0, 240.0])
        // La barra de pestañas hace de barra de título.
        .with_decorations(false)
}

pub struct Ventanas {
    principal: AplicacionKrust,
    separadas: Vec<Separada>,
    siguiente: usize,
    /// Pestañas de las ventanas que se acaban de cerrar.
    cerradas: Vec<(Instant, Vec<PestanaGuardada>)>,
    guardian: Option<Guardian>,
    /// Última sesión escrita, para guardar solo cuando algo cambia.
    sesion_guardada: Sesion,
    revisada_en: Instant,
    /// Ya se pidió un cuadro para cuando termine la pausa de guardado.
    revision_pedida: bool,
    /// Instalador que se abre cuando Krust termine de cerrarse.
    instalador: Option<(Version, PathBuf)>,
}

/// Área de una ventana en píxeles de la pantalla y su escala.
fn area_en_pantalla(info: &ViewportInfo) -> Option<(egui::Rect, f32)> {
    if info.minimized == Some(true) {
        return None;
    }
    let escala = info.native_pixels_per_point.unwrap_or(1.0);
    let rect = info.inner_rect?;
    Some((
        egui::Rect::from_min_max(
            (rect.min.to_vec2() * escala).to_pos2(),
            (rect.max.to_vec2() * escala).to_pos2(),
        ),
        escala,
    ))
}

/// La ventana se ve, o no se sabe.
fn visible(ctx: &egui::Context, id: ViewportId) -> bool {
    ctx.input(|i| i.raw.viewports.get(&id).and_then(ViewportInfo::visible)) != Some(false)
}

impl Ventanas {
    pub fn nueva(contexto: &egui::Context, mut inicio: Inicio) -> Self {
        let guardian = inicio.guardian.take();
        let sesion_guardada = inicio.anterior.clone().unwrap_or_default();
        Self {
            principal: AplicacionKrust::nueva(contexto, inicio),
            separadas: Vec::new(),
            siguiente: 0,
            cerradas: Vec::new(),
            guardian,
            sesion_guardada,
            revisada_en: Instant::now(),
            revision_pedida: false,
            instalador: None,
        }
    }

    fn cuadro(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.principal.hay_otras = !self.separadas.is_empty();
        self.principal.mostrar(ui);
        self.atender_ocultas(&ctx);
        self.compartir_configuracion();
        self.compartir_agentes(&ctx);
        self.mudar_pestanas(&ctx);
        self.cerrar_para_actualizar(&ctx);
        let cerrando = self.cerrar_ventanas(&ctx);
        self.mostrar_separadas(&ctx);
        self.guardar_sesion(&ctx, cerrando);
    }

    /// eframe no dibuja las ventanas minimizadas o tapadas. Sus shells se atienden desde aquí: si no,
    /// se quedarían esperando y nadie avisaría de sus agentes.
    fn atender_ocultas(&self, ctx: &egui::Context) {
        for separada in &self.separadas {
            let mut aplicacion = separada.abrir();
            if visible(ctx, separada.id) || aplicacion.pestanas.is_empty() {
                continue;
            }
            if !std::mem::replace(&mut aplicacion.oculta, true) {
                aplicacion.despertar_a(ViewportId::ROOT);
            }
            aplicacion.atender(ctx, separada.id);
        }
        if !self.separadas.is_empty() {
            // Nadie informa de que una ventana se minimizó: se mira de vez en cuando.
            ctx.request_repaint_after(PAUSA_DE_GUARDADO);
        }
    }

    /// Con todas las ventanas ocultas no hay cuadro: solo se atienden los shells.
    fn sin_cuadro(&mut self, ctx: &egui::Context) {
        let alguna =
            visible(ctx, ViewportId::ROOT) || self.separadas.iter().any(|s| visible(ctx, s.id));
        if alguna {
            return;
        }
        if !self.principal.pestanas.is_empty() {
            self.principal.atender(ctx, ViewportId::ROOT);
        }
        self.atender_ocultas(ctx);
        self.compartir_agentes(ctx);
        let vacia = |a: &AplicacionKrust| a.pestanas.is_empty();
        let mut cerrando = false;
        if vacia(&self.principal) || self.separadas.iter().any(|s| vacia(&s.abrir())) {
            cerrando = self.cerrar_ventanas(ctx);
        }
        self.guardar_sesion(ctx, cerrando);
    }

    /// Lo que se cambió en los Ajustes de una ventana vale para todas.
    fn compartir_configuracion(&mut self) {
        let mut nueva = None;
        if std::mem::take(&mut self.principal.configuracion_cambiada) {
            nueva = Some(self.principal.configuracion.clone());
        }
        for separada in &self.separadas {
            let mut aplicacion = separada.abrir();
            if std::mem::take(&mut aplicacion.configuracion_cambiada) {
                nueva = Some(aplicacion.configuracion.clone());
            }
        }
        let Some(nueva) = nueva else {
            return;
        };
        for separada in &self.separadas {
            separada.abrir().tomar_configuracion(nueva.clone());
        }
        self.principal.tomar_configuracion(nueva);
    }

    /// Cada ventana conoce los agentes de las demás, y desde cualquiera se puede ir a ellos.
    fn compartir_agentes(&mut self, ctx: &egui::Context) {
        let mut salto = avisos::tomar_clic().or(self.principal.salto.take());
        // En una ventana ajena ningún panel tiene el foco.
        let ajenos = |a: &AplicacionKrust| {
            let mut filas = a.agentes.clone();
            filas.iter_mut().for_each(|f| f.activa = false);
            filas
        };
        let mut todos = vec![ajenos(&self.principal)];
        for separada in &self.separadas {
            let mut aplicacion = separada.abrir();
            salto = salto.or(aplicacion.salto.take());
            todos.push(ajenos(&aplicacion));
        }
        let menos = |n: usize| {
            let otras = todos.iter().enumerate().filter(|(i, _)| *i != n);
            otras.flat_map(|(_, f)| f.iter().cloned()).collect()
        };
        if self.principal.tomar_agentes_de_otras(menos(0)) {
            ctx.request_repaint_of(ViewportId::ROOT);
        }
        for (n, separada) in self.separadas.iter().enumerate() {
            if separada.abrir().tomar_agentes_de_otras(menos(n + 1)) {
                ctx.request_repaint_of(separada.id);
            }
        }
        let Some(panel) = salto else {
            return;
        };
        let destino = if self.principal.ir_a(panel) {
            Some(ViewportId::ROOT)
        } else {
            self.separadas
                .iter()
                .find(|s| s.abrir().ir_a(panel))
                .map(|s| s.id)
        };
        // Si ese panel ya se cerró, al menos se trae Krust al frente.
        let destino = destino.unwrap_or(ViewportId::ROOT);
        ctx.send_viewport_cmd_to(destino, ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(destino, ViewportCommand::Focus);
        ctx.request_repaint_of(destino);
    }

    /// Atiende las pestañas que se soltaron fuera de su ventana o se separaron con el teclado.
    fn mudar_pestanas(&mut self, ctx: &egui::Context) {
        let mut pedidas = Vec::new();
        if let Some(mudanza) = self.principal.mudanza.take() {
            pedidas.push((ViewportId::ROOT, mudanza));
        }
        for separada in &self.separadas {
            if let Some(mudanza) = separada.abrir().mudanza.take() {
                pedidas.push((separada.id, mudanza));
            }
        }
        for (origen, mudanza) in pedidas {
            let destino = mudanza
                .lugar
                .and_then(|lugar| Some((self.barra_en(ctx, origen, lugar)?, lugar)));
            if let Some(((destino, x), _)) = destino {
                if let Some(traslado) = self.con(origen, |a| a.extraer(mudanza.pestana)) {
                    self.con(destino, |a| {
                        let posicion = a.posicion_para(x);
                        a.recibir(ctx, traslado, destino, posicion);
                        Some(())
                    });
                    ctx.send_viewport_cmd_to(destino, ViewportCommand::Focus);
                    ctx.request_repaint_of(destino);
                }
            } else if self.con(origen, |a| Some(a.pestanas.len())) > Some(1)
                && let Some(traslado) = self.con(origen, |a| a.extraer(mudanza.pestana))
            {
                // Con una sola pestaña, la ventana nueva sería igual a la que ya hay.
                self.separar(ctx, origen, traslado, mudanza.lugar);
            }
        }
    }

    /// Hace algo con la aplicación de una ventana, si sigue abierta.
    fn con<T>(
        &mut self,
        id: ViewportId,
        hacer: impl FnOnce(&mut AplicacionKrust) -> Option<T>,
    ) -> Option<T> {
        if id == ViewportId::ROOT {
            return hacer(&mut self.principal);
        }
        let separada = self.separadas.iter().find(|s| s.id == id)?;
        hacer(&mut separada.abrir())
    }

    /// Ventana, distinta de `origen`, cuya barra de pestañas está en ese lugar de la pantalla, y a
    /// qué altura de la barra. Si hay varias, la que se usó último, que es la que se ve.
    fn barra_en(
        &self,
        ctx: &egui::Context,
        origen: ViewportId,
        lugar: egui::Pos2,
    ) -> Option<(ViewportId, f32)> {
        let area = |id| ctx.input(|i| i.raw.viewports.get(&id).and_then(area_en_pantalla));
        // La de origen está delante: lo que queda debajo de ella no se ve.
        if area(origen).is_some_and(|(rect, _)| rect.contains(lugar)) {
            return None;
        }
        let mut candidatas = vec![(ViewportId::ROOT, self.principal.enfocada_en)];
        for separada in &self.separadas {
            candidatas.push((separada.id, separada.abrir().enfocada_en));
        }
        let (id, rect, escala) = candidatas
            .into_iter()
            .filter(|(id, _)| *id != origen)
            .filter_map(|(id, usada)| {
                let (rect, escala) = area(id)?;
                rect.contains(lugar).then_some((usada, id, rect, escala))
            })
            .max_by_key(|(usada, ..)| *usada)
            .map(|(_, id, rect, escala)| (id, rect, escala))?;
        let dentro = (lugar - rect.min) / escala;
        (dentro.y <= ALTO_DE_BARRA).then_some((id, dentro.x))
    }

    /// Abre una ventana con esa pestaña, del tamaño de la de origen.
    fn separar(
        &mut self,
        ctx: &egui::Context,
        origen: ViewportId,
        traslado: Traslado,
        lugar: Option<egui::Pos2>,
    ) {
        let info = ctx.input(|i| i.raw.viewports.get(&origen).cloned().unwrap_or_default());
        let defecto = Ventana::default();
        let tam = info
            .inner_rect
            .filter(|r| info.maximized != Some(true) && r.width() >= 480.0 && r.height() >= 240.0)
            .map_or(egui::vec2(defecto.ancho, defecto.alto), |r| r.size());
        let mut inicial = base_de_ventana().with_inner_size(tam);
        if let Some(lugar) = lugar {
            // La pestaña queda bajo el puntero.
            let esquina = lugar.to_vec2() / ctx.pixels_per_point() - egui::vec2(60.0, 16.0);
            inicial = inicial.with_position(esquina.to_pos2());
        } else if let Some(rect) = info.inner_rect {
            inicial = inicial.with_position(rect.min + egui::vec2(40.0, 40.0));
        }
        let id = ViewportId::from_hash_of(("ventana_krust", self.siguiente));
        self.siguiente += 1;
        let configuracion = self.principal.configuracion.clone();
        let mut aplicacion = AplicacionKrust::vacia(configuracion);
        aplicacion.hay_otras = true;
        aplicacion.recibir(ctx, traslado, id, 0);
        self.separadas.push(Separada {
            id,
            aplicacion: Arc::new(Mutex::new(aplicacion)),
            inicial,
        });
    }

    /// Si se pidió instalar la versión nueva, cierra todas las ventanas. La sesión se guarda con las
    /// pestañas de todas, como al cerrarlas seguidas.
    fn cerrar_para_actualizar(&mut self, ctx: &egui::Context) {
        let mut pedido = std::mem::take(&mut self.principal.instalar_actualizacion);
        let mut falta_mirar = self.principal.actualizar.falta_mirar();
        for separada in &self.separadas {
            let mut aplicacion = separada.abrir();
            pedido |= std::mem::take(&mut aplicacion.instalar_actualizacion);
            falta_mirar |= aplicacion.actualizar.falta_mirar();
        }
        if falta_mirar {
            let mut en_marcha = self.principal.en_marcha();
            for separada in &self.separadas {
                en_marcha.append(&mut separada.abrir().en_marcha());
            }
            if self.principal.actualizar.falta_mirar() {
                pedido |= self.principal.actualizar.mirado(en_marcha.clone());
            }
            for separada in &self.separadas {
                let mut aplicacion = separada.abrir();
                if aplicacion.actualizar.falta_mirar() {
                    pedido |= aplicacion.actualizar.mirado(en_marcha.clone());
                }
            }
        }
        let Estado::Lista(version, ruta, _) = actualizaciones::estado() else {
            return;
        };
        if !pedido {
            return;
        }
        // El instalador tendría que cerrarlo a la fuerza.
        if crate::pty::hay_otro_krust() {
            actualizaciones::anotar_fallo(
                "Hay otro Krust abierto. Ciérralo y vuelve a intentarlo.".to_owned(),
            );
            self.principal.actualizar.abrir();
            return;
        }
        self.principal.terminar_ajustes(ctx);
        for separada in std::mem::take(&mut self.separadas) {
            let mut aplicacion = separada.abrir();
            aplicacion.terminar_ajustes(ctx);
            self.cerradas
                .push((Instant::now(), aplicacion.pestanas_guardadas().0));
        }
        self.principal.cerrada = true;
        self.instalador = Some((version, ruta));
    }

    /// Quita las ventanas que terminaron. Devuelve si Krust se está cerrando del todo.
    fn cerrar_ventanas(&mut self, ctx: &egui::Context) -> bool {
        self.cerradas.retain(|(c, _)| c.elapsed() < CIERRE_SEGUIDO);
        let cerradas = &mut self.cerradas;
        // Se podrán reabrir desde otra ventana.
        let mut para_reabrir = Vec::new();
        self.separadas.retain(|separada| {
            let mut aplicacion = separada.abrir();
            let termino = aplicacion.termino();
            if termino {
                aplicacion.soltar_avisos();
                para_reabrir.append(&mut aplicacion.cerradas);
            }
            if termino && !aplicacion.pestanas.is_empty() {
                let pestanas = aplicacion.pestanas_guardadas().0;
                para_reabrir.extend(pestanas.iter().map(|p| (Instant::now(), p.clone())));
                cerradas.push((Instant::now(), pestanas));
            }
            !termino
        });
        self.principal.sumar_cerradas(para_reabrir);
        if !self.principal.termino() {
            return false;
        }
        let pedido = ctx.input(|i| i.viewport().close_requested());
        let ultima = self
            .separadas
            .iter()
            .enumerate()
            .max_by_key(|(_, s)| s.abrir().enfocada_en)
            .map(|(i, _)| i);
        let Some(indice) = ultima else {
            if !pedido {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            return true;
        };
        if pedido {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        let mut para_reabrir = std::mem::take(&mut self.principal.cerradas);
        if !self.principal.pestanas.is_empty() {
            let pestanas = self.principal.pestanas_guardadas().0;
            para_reabrir.extend(pestanas.iter().map(|p| (Instant::now(), p.clone())));
            self.cerradas.push((Instant::now(), pestanas));
        }
        self.principal.soltar_avisos();
        self.reemplazar_principal(ctx, indice);
        self.principal.sumar_cerradas(para_reabrir);
        false
    }

    /// La ventana principal pasa a ser la separada `indice`: con sus pestañas y en su lugar.
    fn reemplazar_principal(&mut self, ctx: &egui::Context, indice: usize) {
        let separada = self.separadas.remove(indice);
        let vacia = AplicacionKrust::vacia(self.principal.configuracion.clone());
        let mut nueva = std::mem::replace(&mut *separada.abrir(), vacia);
        nueva.pasar_a(ctx, ViewportId::ROOT);
        self.principal = nueva;
        let info = ctx.input(|i| i.raw.viewports.get(&separada.id).cloned());
        let ordenar = |orden| ctx.send_viewport_cmd(orden);
        if let Some(info) = info {
            let maximizada = info.maximized == Some(true);
            let minimizada = info.minimized == Some(true);
            ordenar(ViewportCommand::Minimized(minimizada));
            ordenar(ViewportCommand::Maximized(false));
            if let Some((rect, escala)) = area_en_pantalla(&info) {
                let esquina = rect.min.to_vec2() / ctx.pixels_per_point();
                ordenar(ViewportCommand::OuterPosition(esquina.to_pos2()));
                if !maximizada {
                    ordenar(ViewportCommand::InnerSize(rect.size() / escala));
                }
            }
            if maximizada {
                ordenar(ViewportCommand::Maximized(true));
            }
            if !minimizada {
                ordenar(ViewportCommand::Focus);
            }
        }
        ctx.request_repaint();
    }

    fn mostrar_separadas(&self, ctx: &egui::Context) {
        for separada in &self.separadas {
            let aplicacion = Arc::clone(&separada.aplicacion);
            let id = separada.id;
            ctx.show_viewport_deferred(separada.id, separada.inicial.clone(), move |ui, _| {
                let mut aplicacion = aplicacion.lock().unwrap_or_else(PoisonError::into_inner);
                if std::mem::take(&mut aplicacion.oculta) {
                    aplicacion.despertar_a(id);
                }
                let antes = aplicacion.resumen_de_agentes();
                aplicacion.mostrar(ui);
                // La principal atiende lo que esta pida, y guarda la sesión de todas.
                let ctx = ui.ctx();
                if aplicacion.termino()
                    || aplicacion.mudanza.is_some()
                    || aplicacion.configuracion_cambiada
                    || aplicacion.salto.is_some()
                    || aplicacion.resumen_de_agentes() != antes
                {
                    ctx.request_repaint_of(ViewportId::ROOT);
                } else {
                    ctx.request_repaint_after_for(PAUSA_DE_GUARDADO, ViewportId::ROOT);
                }
            });
        }
    }

    /// Las pestañas de todas las ventanas, como si estuvieran en una sola.
    fn sesion_actual(&self, ctx: &egui::Context, cerrando: bool) -> Sesion {
        let (mut pestanas, activa) = self.principal.pestanas_guardadas();
        for separada in &self.separadas {
            pestanas.extend(separada.abrir().pestanas_guardadas().0);
        }
        // Con todo cerrado a mano (la última pestaña también) no se resucita nada.
        if cerrando && !pestanas.is_empty() {
            pestanas.extend(self.cerradas.iter().flat_map(|(_, p)| p.iter().cloned()));
        }
        Sesion {
            activa,
            ventana: self.ventana_actual(ctx),
            pestanas,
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
        if !self.principal.configuracion.restaurar_sesion {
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
        let actual = self.sesion_actual(ctx, ya);
        // Sin terminales (se cerró la última) se conserva lo último guardado.
        if actual.pestanas.is_empty() || actual == self.sesion_guardada {
            return;
        }
        match guardian.guardar(&actual) {
            Ok(()) => self.sesion_guardada = actual,
            // Queda pendiente: se reintenta después de la pausa.
            Err(error) => {
                self.principal.aviso = Some(error);
                ctx.request_repaint_after(PAUSA_DE_GUARDADO);
            }
        }
    }
}

impl Drop for Ventanas {
    fn drop(&mut self) {
        avisos::terminar();
        if let Some((version, ruta)) = self.instalador.take()
            && let Err(error) = actualizaciones::ejecutar(version, &ruta)
        {
            // Ya no hay ventana donde mostrarlo.
            crate::registro::anotar(&error);
        }
    }
}

impl eframe::App for Ventanas {
    fn logic(&mut self, ctx: &egui::Context, _marco: &mut eframe::Frame) {
        if self.principal.configuracion.buscar_actualizaciones {
            actualizaciones::revisar(ctx);
        }
        self.sin_cuadro(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _marco: &mut eframe::Frame) {
        self.cuadro(ui);
    }

    /// Si el sistema no avisó de que se soltó el botón (al cambiar de programa o al capturar la
    /// pantalla en pleno arrastre), egui seguiría arrastrando hasta el clic siguiente.
    fn raw_input_hook(&mut self, ctx: &egui::Context, entrada: &mut egui::RawInput) {
        let hay_boton = |e: &egui::Event| matches!(e, egui::Event::PointerButton { .. });
        if entrada.events.iter().any(hay_boton) {
            return;
        }
        // Con el dedo o el lápiz no hay botón físico que mirar.
        let arrastra = ctx.input_for(entrada.viewport_id, |i| {
            let pulsado = i.pointer.button_down(egui::PointerButton::Primary) && !i.any_touches();
            pulsado.then(|| (i.pointer.latest_pos(), i.modifiers))
        });
        if let Some((donde, modifiers)) = arrastra
            && raton::ningun_boton_pulsado()
        {
            entrada.events.push(egui::Event::PointerButton {
                pos: donde.unwrap_or_default(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
            });
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::argumentos::Argumentos;
    use crate::configuracion::{Configuracion, Perfil};

    fn cuadro(ctx: &egui::Context, ventanas: &mut Ventanas) {
        let entrada = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 600.0),
            )),
            ..Default::default()
        };
        ctx.run_ui(entrada, |ui| ventanas.cuadro(ui))
            .textures_delta
            .clear();
    }

    fn ids(aplicacion: &AplicacionKrust) -> Vec<usize> {
        aplicacion.pestanas.iter().map(|p| p.id).collect()
    }

    #[test]
    fn una_pestana_se_separa_con_su_panel_y_sobrevive_a_la_principal() {
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let perfil = Perfil {
            nombre: "X".to_owned(),
            programa: "krust-programa-inexistente".to_owned(),
            ..Default::default()
        };
        let inicio = Inicio {
            configuracion: Configuracion {
                perfiles: vec![perfil.clone()],
                ssh_desde_config: false,
                ..Default::default()
            },
            aviso: None,
            argumentos: Argumentos::default(),
            guardian: None,
            anterior: None,
            primera_vez: false,
        };
        let mut v = Ventanas::nueva(&ctx, inicio);
        v.principal.agregar_pestana(&ctx, perfil, None);
        cuadro(&ctx, &mut v);
        let originales = ids(&v.principal);
        let panel = v.principal.pestanas[1].enfocado;

        let pedir = |v: &mut Ventanas, pestana| {
            v.principal.mudanza = Some(Mudanza {
                pestana,
                lugar: None,
            });
            cuadro(&ctx, v);
        };
        pedir(&mut v, originales[1]);
        assert_eq!(ids(&v.principal), originales[..1]);
        assert_eq!(v.separadas.len(), 1);
        assert_eq!(ids(&v.separadas[0].abrir()), originales[1..]);
        assert!(v.separadas[0].abrir().paneles.contains_key(&panel));
        assert!(!v.principal.paneles.contains_key(&panel));
        assert_eq!(v.sesion_actual(&ctx, false).pestanas.len(), 2);

        // La única pestaña de una ventana no se separa: quedaría una ventana vacía.
        pedir(&mut v, originales[0]);
        assert_eq!(v.separadas.len(), 1);

        // Al cerrar la principal, la otra ocupa su lugar con el mismo panel.
        v.principal.cerrada = true;
        cuadro(&ctx, &mut v);
        assert!(v.separadas.is_empty());
        assert_eq!(ids(&v.principal), originales[1..]);
        assert!(v.principal.paneles.contains_key(&panel));
        assert!(!v.principal.termino());
        // La recién cerrada solo se recupera si Krust se cierra a continuación.
        assert_eq!(v.sesion_actual(&ctx, false).pestanas.len(), 1);
        assert_eq!(v.sesion_actual(&ctx, true).pestanas.len(), 2);
    }
}
