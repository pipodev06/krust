//! Botón de acción de la interfaz: ícono y texto, o solo uno de los dos según Ajustes.

use eframe::egui;

use crate::configuracion::Botones;

pub struct Boton<'a> {
    icono: &'a str,
    texto: &'a str,
    ayuda: &'a str,
    puede: bool,
    angosto: bool,
    marcado: bool,
}

/// Guarda la preferencia para todos los botones.
pub fn fijar_estilo(ctx: &egui::Context, estilo: Botones) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("estilo_de_botones"), estilo));
}

fn estilo(ctx: &egui::Context) -> Botones {
    ctx.data(|d| d.get_temp(egui::Id::unique("estilo_de_botones")))
        .unwrap_or_default()
}

/// Lo que se lee en un botón. Sin `texto`, su nombre debe salir al pasar el mouse.
fn contenido(estilo: Botones, angosto: bool, icono: &str, texto: &str) -> String {
    match estilo {
        _ if angosto => icono.to_owned(),
        Botones::IconoYTexto => format!("{icono}  {texto}"),
        Botones::Icono => icono.to_owned(),
        Botones::Texto => texto.to_owned(),
    }
}

impl<'a> Boton<'a> {
    pub fn nuevo(icono: &'a str, texto: &'a str) -> Self {
        Self {
            icono,
            texto,
            ayuda: "",
            puede: true,
            angosto: false,
            marcado: false,
        }
    }

    /// Lo que el nombre no dice: qué hará, o su atajo.
    pub fn ayuda(mut self, ayuda: &'a str) -> Self {
        self.ayuda = ayuda;
        self
    }

    pub fn puede(mut self, puede: bool) -> Self {
        self.puede = puede;
        self
    }

    /// No hay sitio para el texto.
    pub fn angosto(mut self, angosto: bool) -> Self {
        self.angosto = angosto;
        self
    }

    /// Una opción encendida.
    pub fn marcado(mut self, marcado: bool) -> Self {
        self.marcado = marcado;
        self
    }

    /// Ancho que ocuparía con su texto, para decidir si caben todos.
    pub fn ancho(&self, ui: &egui::Ui) -> f32 {
        let texto = contenido(estilo(ui.ctx()), false, self.icono, self.texto);
        let fuente = egui::TextStyle::Button.resolve(ui.style());
        let color = ui.visuals().text_color();
        let ancho = ui.painter().layout_no_wrap(texto, fuente, color).size().x;
        (ancho + 2.0 * ui.spacing().button_padding.x).max(ui.spacing().interact_size.y)
    }

    fn ayuda_completa(&self, ctx: &egui::Context) -> String {
        let sin_texto = self.angosto || estilo(ctx) == Botones::Icono;
        match (sin_texto, self.ayuda) {
            (true, "") => self.texto.to_owned(),
            (true, ayuda) => format!("{} · {ayuda}", self.texto),
            (false, ayuda) => ayuda.to_owned(),
        }
    }

    pub fn mostrar(self, ui: &mut egui::Ui) -> egui::Response {
        let lado = ui.spacing().interact_size.y;
        let texto = contenido(estilo(ui.ctx()), self.angosto, self.icono, self.texto);
        let boton = egui::Button::new(texto)
            .selected(self.marcado)
            .min_size(egui::vec2(lado, lado));
        let resp = ui.add_enabled(self.puede, boton);
        let ayuda = self.ayuda_completa(ui.ctx());
        if ayuda.is_empty() {
            resp
        } else {
            resp.on_hover_text(&ayuda).on_disabled_hover_text(ayuda)
        }
    }

    /// Lo mismo, abriendo un menú.
    pub fn menu<R>(
        self,
        ui: &mut egui::Ui,
        agregar: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<Option<R>> {
        let texto = contenido(estilo(ui.ctx()), self.angosto, self.icono, self.texto);
        let ayuda = self.ayuda_completa(ui.ctx());
        let mut menu = ui.menu_button(texto, agregar);
        if !ayuda.is_empty() {
            menu.response = menu.response.on_hover_text(ayuda);
        }
        menu
    }
}

/// Menú de una fila: con clic derecho o, si tiene el teclado, con la tecla Menú o Mayús+F10. Sale
/// bajo la fila y no en el puntero, como el de las pestañas.
pub fn menu_de_fila<'a>(ui: &egui::Ui, fila: &'a egui::Response, sangria: f32) -> egui::Popup<'a> {
    let con_teclado = fila.has_focus()
        && ui.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::Menu)
                || i.consume_key(egui::Modifiers::SHIFT, egui::Key::F10)
        });
    if con_teclado {
        egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(fila));
    }
    let donde = fila.rect.left_bottom() + egui::vec2(sangria, 0.0);
    egui::Popup::context_menu(fila).at_position(donde)
}

/// Cuántos de estos botones, empezando por el primero, pueden llevar texto si a su lado deben
/// quedar libres `reservado` px. Los demás van solo con su ícono.
pub fn cuantos_con_texto(ui: &egui::Ui, botones: &[&Boton], reservado: f32) -> usize {
    let lado = ui.spacing().interact_size.y;
    let separacion = ui.spacing().item_spacing.x;
    let minimo = botones.len() as f32 * (lado + separacion);
    let mut libre = ui.available_width() - reservado - minimo;
    let cabe = |boton: &&&Boton| {
        libre -= boton.ancho(ui) - lado;
        libre >= 0.0
    };
    botones.iter().take_while(cabe).count()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn un_boton_nunca_queda_vacio_y_angosto_deja_el_icono() {
        for estilo in [Botones::IconoYTexto, Botones::Icono, Botones::Texto] {
            assert!(!contenido(estilo, false, "+", "Agregar").is_empty());
            assert_eq!(contenido(estilo, true, "+", "Agregar"), "+");
        }
        assert_eq!(contenido(Botones::Texto, false, "+", "Agregar"), "Agregar");
    }
}
