//! Sección «Prompt» de los ajustes: editor visual del prompt propio y guía para instalar Starship.

use eframe::egui;
use egui_phosphor::regular as iconos;

use super::{
    ACTIVAR_FUERA, Ajustes, DESACTIVAR_FUERA, advertencia, estilo_de_starship, guia_de_starship,
    orden_copiable, rgb_de,
};
use crate::configuracion::prompt::{self, Dato, EstiloPrompt, Prompt};
use crate::interfaz::botones::Boton;
use crate::interfaz::{enlaces, glifos, tema};

/// Un trozo de la vista previa: texto, color de letra y fondo.
type Trozo = (String, egui::Color32, Option<egui::Color32>);

fn color_de(texto: &str) -> egui::Color32 {
    let [r, g, b] = rgb_de(texto, egui::Color32::GRAY);
    egui::Color32::from_rgb(r, g, b)
}

fn boton_de_color(ui: &mut egui::Ui, campo: &mut String) {
    let mut rgb = rgb_de(campo, egui::Color32::GRAY);
    if ui.color_edit_button_srgb(&mut rgb).changed() {
        *campo = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
    }
}

/// Los datos con valores de ejemplo, como los dibujaría Starship.
fn trozos_de_ejemplo(prompt: &Prompt) -> Vec<Trozo> {
    let mut trozos: Vec<Trozo> = Vec::new();
    let mut anterior = None;
    for pieza in prompt.visibles() {
        let color = color_de(&pieza.color);
        let letra = color_de(prompt::contraste(&pieza.color));
        let ejemplo = match pieza.dato {
            Dato::Lenguajes if prompt.nombre_del_lenguaje => "\u{f1617} rust v1.92",
            dato => dato.ejemplo(),
        };
        match prompt.estilo {
            EstiloPrompt::Simple => trozos.push((format!("{ejemplo} "), color, None)),
            EstiloPrompt::Capsulas => trozos.extend([
                ("\u{e0b6}".to_owned(), color, None),
                (ejemplo.to_owned(), letra, Some(color)),
                ("\u{e0b4} ".to_owned(), color, None),
            ]),
            EstiloPrompt::Flechas => {
                if let Some(previo) = anterior {
                    trozos.push(("\u{e0b0}".to_owned(), previo, Some(color)));
                }
                trozos.push((format!(" {ejemplo} "), letra, Some(color)));
                anterior = Some(color);
            }
        }
    }
    if let Some(previo) = anterior {
        trozos.push(("\u{e0b0} ".to_owned(), previo, None));
    }
    trozos
}

/// Un trozo con sus iconos, como en la terminal: una letra por celda.
fn dibujar_trozo(
    pintor: &egui::Painter,
    lugar: egui::Pos2,
    celda: egui::Vec2,
    texto: &str,
    (color, fondo): (egui::Color32, Option<egui::Color32>),
    fuente: &egui::FontId,
) {
    let zona = |desde: usize, cuantas: usize| {
        egui::Rect::from_min_size(
            lugar + egui::vec2(desde as f32 * celda.x, 0.0),
            egui::vec2(cuantas as f32 * celda.x, celda.y),
        )
    };
    if let Some(fondo) = fondo {
        pintor.rect_filled(zona(0, texto.chars().count()), 0.0, fondo);
    }
    for (n, letra) in texto.chars().enumerate() {
        if glifos::es_union(letra) {
            glifos::dibujar_union(pintor, zona(n, 1), letra, color);
        } else if glifos::es_icono(letra) {
            // En los ejemplos, a un icono siempre le sigue un espacio.
            glifos::dibujar_icono(pintor, glifos::con_aire(zona(n, 2)), letra, fuente, color);
        } else if letra != ' ' {
            let donde = zona(n, 1).min;
            pintor.text(donde, egui::Align2::LEFT_TOP, letra, fuente.clone(), color);
        }
    }
}

impl Ajustes {
    pub(super) fn prompt(&mut self, ui: &mut egui::Ui) {
        ui.heading("Prompt");
        ui.add_space(4.0);
        ui.label("La línea que aparece antes de cada comando. La dibuja Starship.");
        ui.add_space(8.0);
        ui.checkbox(
            &mut self.borrador.usar_starship,
            "Usar Starship en PowerShell dentro de Krust",
        );
        let usar = self.borrador.usar_starship;
        ui.add_enabled_ui(usar, |ui| {
            ui.checkbox(
                &mut self.borrador.prompt.activo,
                "Usar un prompt propio de Krust",
            )
            .on_hover_text("Tu starship.toml no se toca: vuelve a valer al quitar esta casilla.");
        });
        if usar && !self.starship[0] {
            advertencia(ui, "Starship no está instalado: abajo tienes cómo hacerlo.");
        }
        if usar && self.borrador.prompt.activo {
            ui.weak("Se ve en las pestañas nuevas; en ellas, lo que cambies sale en el siguiente prompt.");
            ui.add_space(12.0);
            self.editor_de_prompt(ui);
        } else {
            ui.weak("Solo cambia Krust, en las pestañas nuevas. Fuera de Krust manda tu $PROFILE.");
            self.abrir_starship_toml(ui);
        }
        ui.add_space(16.0);
        egui::CollapsingHeader::new("Instalar Starship")
            .default_open(!self.starship[0])
            .show(ui, |ui| self.guia_de_instalacion(ui));
    }

    fn editor_de_prompt(&mut self, ui: &mut egui::Ui) {
        self.muestra_del_prompt(ui);
        ui.add_space(12.0);
        let prompt = &mut self.borrador.prompt;
        egui::Grid::new("prompt_general")
            .num_columns(2)
            .spacing([24.0, 12.0])
            .show(ui, |ui| {
                ui.label("Estilo");
                ui.horizontal(|ui| {
                    for (estilo, nombre) in [
                        (EstiloPrompt::Simple, "Simple"),
                        (EstiloPrompt::Capsulas, "Cápsulas"),
                        (EstiloPrompt::Flechas, "Flechas"),
                    ] {
                        ui.selectable_value(&mut prompt.estilo, estilo, nombre);
                    }
                });
                ui.end_row();

                ui.label("Líneas");
                ui.vertical(|ui| {
                    ui.checkbox(&mut prompt.dos_lineas, "Escribir el comando en otra línea");
                    ui.checkbox(
                        &mut prompt.linea_en_blanco,
                        "Dejar una línea en blanco antes de cada prompt",
                    );
                    ui.checkbox(
                        &mut prompt.nombre_del_lenguaje,
                        "Escribir también el nombre del lenguaje",
                    );
                });
                ui.end_row();

                ui.label("Símbolo");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut prompt.simbolo)
                            .font(egui::TextStyle::Monospace)
                            .char_limit(prompt::LARGO_DEL_SIMBOLO)
                            .desired_width(70.0),
                    );
                    boton_de_color(ui, &mut prompt.color_simbolo);
                    for simbolo in ["❯", "➜", "λ", "$", ">"] {
                        if ui
                            .selectable_label(
                                prompt.simbolo == simbolo,
                                egui::RichText::new(simbolo).monospace(),
                            )
                            .clicked()
                        {
                            prompt.simbolo = simbolo.to_owned();
                        }
                    }
                });
                ui.end_row();
            });
        ui.weak("Si el último comando falló, el símbolo sale en rojo.");
        ui.add_space(12.0);
        ui.strong("Datos, en orden");
        ui.add_space(4.0);
        let ultima = prompt.piezas.len().saturating_sub(1);
        let mut mover = None;
        egui::Grid::new("prompt_datos")
            .num_columns(4)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                for (n, pieza) in prompt.piezas.iter_mut().enumerate() {
                    let nombre = pieza.dato.nombre();
                    ui.checkbox(&mut pieza.visible, nombre);
                    boton_de_color(ui, &mut pieza.color);
                    ui.horizontal(|ui| {
                        let alto = ui.spacing().interact_size.y;
                        let mut flecha = |icono, pista, puede, otra| {
                            if ui
                                .add_enabled(
                                    puede,
                                    egui::Button::new(icono).min_size(egui::Vec2::splat(alto)),
                                )
                                .on_hover_text(format!("{pista} «{nombre}»"))
                                .clicked()
                            {
                                mover = Some((n, otra));
                            }
                        };
                        let (subir, bajar) = (n.saturating_sub(1), n + 1);
                        flecha(egui_phosphor::regular::ARROW_UP, "Adelantar", n > 0, subir);
                        flecha(
                            egui_phosphor::regular::ARROW_DOWN,
                            "Atrasar",
                            n < ultima,
                            bajar,
                        );
                    });
                    // Los iconos son de la fuente de la terminal.
                    ui.weak(egui::RichText::new(pieza.dato.ejemplo()).monospace());
                    ui.end_row();
                }
            });
        if let Some((de, a)) = mover {
            prompt.piezas.swap(de, a);
        }
        ui.weak("Git, el lenguaje y la duración solo salen cuando hay algo que mostrar.");
        self.restablecer(ui, |b, d| {
            b.prompt = Prompt {
                activo: b.prompt.activo,
                ..d.prompt
            };
        });
    }

    /// Cómo quedaría, con la fuente y los colores de la terminal.
    fn muestra_del_prompt(&self, ui: &mut egui::Ui) {
        const TAMANO_MINIMO: f32 = 6.0;
        let paleta = tema::paleta_actual(ui.ctx());
        let b = &self.borrador;
        let prompt = &b.prompt;
        let mut datos = trozos_de_ejemplo(prompt);
        let comando: [Trozo; 2] = [
            (
                format!("{} ", prompt.simbolo),
                color_de(&prompt.color_simbolo),
                None,
            ),
            ("cargo test".to_owned(), paleta.texto, None),
        ];
        let mut lineas = Vec::new();
        if prompt.dos_lineas && !datos.is_empty() {
            lineas.extend([datos, comando.to_vec()]);
        } else {
            datos.extend(comando);
            lineas.push(datos);
        }
        let celdas = lineas
            .iter()
            .map(|l| l.iter().map(|(t, ..)| t.chars().count()).sum::<usize>())
            .max()
            .unwrap_or(0) as f32;
        let ancho = ui.available_width();
        // Si no cabe, se achica: cortada no se vería el final.
        let mut tamano = b.tamano_fuente;
        let mut ancho_de_celda =
            ui.fonts_mut(|f| f.glyph_width(&egui::FontId::monospace(tamano), 'M'));
        while tamano > TAMANO_MINIMO && ancho_de_celda * celdas + 24.0 > ancho {
            tamano = (tamano - 0.5).max(TAMANO_MINIMO);
            ancho_de_celda = ui.fonts_mut(|f| f.glyph_width(&egui::FontId::monospace(tamano), 'M'));
        }
        let fuente = egui::FontId::monospace(tamano);
        let alto = (tamano * b.interlineado).round();
        let tam = egui::vec2(
            (ancho_de_celda * celdas + 24.0).max(640.0).min(ancho),
            alto * lineas.len() as f32 + 24.0,
        );
        let (rect, _) = ui.allocate_exact_size(tam, egui::Sense::hover());
        let pintor = ui.painter_at(rect);
        pintor.rect(
            rect,
            6.0,
            paleta.fondo,
            egui::Stroke::new(1.0, paleta.borde),
            egui::StrokeKind::Inside,
        );
        let celda = egui::vec2(ancho_de_celda, alto);
        for (n, linea) in lineas.into_iter().enumerate() {
            let mut lugar = rect.min + egui::vec2(12.0, 12.0 + n as f32 * alto);
            for (texto, color, fondo) in linea {
                dibujar_trozo(&pintor, lugar, celda, &texto, (color, fondo), &fuente);
                lugar.x += celda.x * texto.chars().count() as f32;
            }
        }
    }

    fn abrir_starship_toml(&mut self, ui: &mut egui::Ui) {
        let Some(ruta) = estilo_de_starship().filter(|r| r.is_file()) else {
            return;
        };
        ui.add_space(6.0);
        if Boton::nuevo(iconos::ARROW_SQUARE_OUT, "Abrir starship.toml")
            .mostrar(ui)
            .clicked()
        {
            let destino = enlaces::Destino::Archivo {
                ruta,
                linea: None,
                columna: None,
            };
            if let Err(error) = enlaces::abrir(&destino, &self.borrador.editor) {
                self.mensaje = Some(error);
            }
        }
    }

    fn guia_de_instalacion(&self, ui: &mut egui::Ui) {
        ui.label(
            "Usa una Nerd Font (la incluida lo es) y ejecuta los pasos que falten, en orden. El \
             estilo no hace falta con el prompt propio de Krust.",
        );
        let shell = std::env::var("SHELL").unwrap_or_default();
        let pasos = guia_de_starship(std::env::consts::OS, &shell);
        for ((que, orden), hecho) in pasos.into_iter().zip(self.starship) {
            ui.add_space(8.0);
            if hecho {
                ui.colored_label(
                    ui.visuals().text_color(),
                    format!("{}  {que}: hecho", egui_phosphor::regular::CHECK_CIRCLE),
                );
                if que == ACTIVAR_FUERA {
                    ui.weak("Para tenerlo solo en Krust, quítalo de tu perfil con esta orden:");
                    orden_copiable(ui, DESACTIVAR_FUERA);
                }
            } else {
                ui.label(format!("{}  {que}", egui_phosphor::regular::CIRCLE));
                orden_copiable(ui, &orden);
            }
        }
        ui.add_space(8.0);
        ui.weak("Krust no toca los archivos de tu shell: esas líneas las ejecutas tú. El cambio se ve en las pestañas nuevas.");
    }
}
