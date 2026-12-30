//! Paleta de comandos: una lista filtrable con todo lo que se puede hacer desde el teclado.

use std::borrow::Cow;

use eframe::egui;

use super::atajos::Orden;
use super::buscar_ajuste::Opcion;
use super::tema;

/// Lo que se ejecuta al elegir una entrada.
#[derive(Clone)]
pub enum Accion {
    Orden(Orden),
    /// Nueva pestaña con el perfil número `n`.
    NuevaPestanaCon(usize),
    AbrirConfiguracion,
    /// Guardar la pestaña activa como proyecto.
    GuardarProyecto,
    AbrirProyecto(String),
    QuitarProyecto(String),
    /// Ir a la pestaña abierta con ese identificador.
    IrAPestana(usize),
    /// Escribir en la terminal el comando guardado con ese nombre.
    UsarGuardado(String),
    /// Una opción de Ajustes.
    Ajuste(&'static Opcion),
}

pub struct Entrada {
    pub etiqueta: String,
    /// Otras palabras con las que se encuentra. No se ven.
    pub claves: Cow<'static, str>,
    pub atajo: String,
    pub accion: Accion,
}

pub enum Resultado {
    Abierta,
    Cerrar,
    Ejecutar(Accion),
}

pub struct Paleta {
    filtro: String,
    seleccion: usize,
}

/// Minúsculas y sin tildes, para que «pestana» encuentre «Pestaña».
fn normalizar(texto: &str) -> String {
    texto
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            'ñ' => 'n',
            otro => otro,
        })
        .collect()
}

/// Si el texto contiene todas las palabras del filtro.
pub fn coincide(texto: &str, filtro: &str) -> bool {
    let texto = normalizar(texto);
    normalizar(filtro)
        .split_whitespace()
        .all(|palabra| texto.contains(palabra))
}

/// Posiciones de las entradas que coinciden. Las que solo lo hacen por sus otras palabras van
/// después.
fn filtrar(entradas: &[Entrada], filtro: &str) -> Vec<usize> {
    let mut visibles: Vec<(bool, usize)> = entradas
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let por_nombre = coincide(&e.etiqueta, filtro);
            let texto = format!("{} {}", e.etiqueta, e.claves);
            (por_nombre || coincide(&texto, filtro)).then_some((!por_nombre, i))
        })
        .collect();
    visibles.sort_unstable();
    visibles.into_iter().map(|(_, i)| i).collect()
}

impl Paleta {
    pub fn nueva() -> Self {
        Self {
            filtro: String::new(),
            seleccion: 0,
        }
    }

    pub fn mostrar(&mut self, ctx: &egui::Context, entradas: &[Entrada]) -> Resultado {
        let (abajo, arriba, intro, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            )
        });
        if escape {
            return Resultado::Cerrar;
        }
        let visibles = filtrar(entradas, &self.filtro);
        if abajo && !visibles.is_empty() {
            self.seleccion = (self.seleccion + 1) % visibles.len();
        }
        if arriba && !visibles.is_empty() {
            self.seleccion = (self.seleccion + visibles.len() - 1) % visibles.len();
        }
        self.seleccion = self.seleccion.min(visibles.len().saturating_sub(1));

        let mut elegida = None;
        if intro && let Some(&i) = visibles.get(self.seleccion) {
            elegida = Some(i);
        }
        // Deja sitio para el marco en una ventana angosta.
        let ancho = (ctx.content_rect().width() - 48.0).min(520.0);
        egui::Window::new("paleta_de_comandos")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 48.0))
            .default_width(ancho)
            .max_width(ancho)
            .show(ctx, |ui| {
                let campo = ui.add(
                    tema::campo(&mut self.filtro)
                        .hint_text("Buscar comandos, ajustes, pestañas y servidores…")
                        .desired_width(f32::INFINITY),
                );
                campo.request_focus();
                if campo.changed() {
                    self.seleccion = 0;
                }
                ui.add_space(4.0);
                if visibles.is_empty() {
                    ui.weak("Nada coincide.");
                }
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (posicion, &i) in visibles.iter().enumerate() {
                            let entrada = &entradas[i];
                            let marcada = posicion == self.seleccion;
                            ui.horizontal(|ui| {
                                let fila = ui.selectable_label(marcada, &entrada.etiqueta);
                                if marcada && (abajo || arriba) {
                                    fila.scroll_to_me(None);
                                }
                                if fila.clicked() {
                                    elegida = Some(i);
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| ui.weak(&entrada.atajo),
                                );
                            });
                        }
                    });
            });
        match elegida {
            Some(i) => Resultado::Ejecutar(entradas[i].accion.clone()),
            None => Resultado::Abierta,
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn entrada(etiqueta: &str) -> Entrada {
        Entrada {
            etiqueta: etiqueta.to_owned(),
            claves: "".into(),
            atajo: String::new(),
            accion: Accion::AbrirConfiguracion,
        }
    }

    #[test]
    fn el_filtro_ignora_tildes_mayusculas_y_orden_de_las_palabras() {
        let entradas = [
            entrada("Nueva pestaña"),
            entrada("Cerrar el panel"),
            entrada("Mover pestaña a la derecha"),
        ];
        assert_eq!(filtrar(&entradas, "PESTANA"), [0, 2]);
        assert_eq!(filtrar(&entradas, "derecha mover"), [2]);
        assert_eq!(filtrar(&entradas, ""), [0, 1, 2]);
        assert!(filtrar(&entradas, "zzz").is_empty());

        let con_claves = Entrada {
            claves: "panel".into(),
            ..entrada("Otra cosa")
        };
        let entradas = [con_claves, entrada("Cerrar el panel")];
        assert_eq!(filtrar(&entradas, "panel"), [1, 0]);
    }
}
