//! Ajustes como pestaña: secciones a la izquierda y las opciones a la derecha. Editan una
//! copia de la configuración, que se escribe y se aplica sola tras cada cambio.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;

use super::atajos;
use crate::configuracion::{
    AnchoPestanas, Configuracion, INSTALAR_POWERSHELL, Perfil, Tema, falta_powershell_7,
};
use crate::terminal::grilla::FormaCursor;

/// Pausa sin cambios tras la que se guarda.
const PAUSA: Duration = Duration::from_millis(400);

/// Lo que el usuario pidió en la pestaña de ajustes.
pub enum Resultado {
    /// Cambió algo: esta es la configuración nueva, ya escrita en el archivo.
    Guardada(Box<Configuracion>),
    /// Pulsó «Recargar»: hay que leer de nuevo el archivo.
    Recargar,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Seccion {
    #[default]
    Apariencia,
    Terminal,
    Perfiles,
    Atajos,
    Avanzado,
}

impl Seccion {
    const TODAS: [(Seccion, &'static str); 5] = [
        (Seccion::Apariencia, "Apariencia"),
        (Seccion::Terminal, "Terminal"),
        (Seccion::Perfiles, "Perfiles"),
        (Seccion::Atajos, "Atajos"),
        (Seccion::Avanzado, "Avanzado"),
    ];
}

#[derive(Default)]
pub struct Ajustes {
    borrador: Configuracion,
    /// Como estaba al abrir la pestaña, para poder volver atrás.
    inicial: Configuracion,
    /// Lo último que se guardó.
    guardada: Configuracion,
    /// El borrador en el cuadro anterior, y cuándo cambió si aún no se guarda.
    visto: Configuracion,
    cambiado: Option<Instant>,
    mensaje: Option<String>,
    seccion: Seccion,
    /// Fuentes `.ttf`/`.otf` encontradas: (nombre, ruta).
    fuentes: Vec<(String, String)>,
    /// Recomendar que se instale PowerShell 7.
    falta_powershell: bool,
}

/// Carpetas donde se buscan fuentes propias, además de la ruta escrita a mano.
/// `#rrggbb` de un color.
fn hex_de(c: egui::Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// RGB de un texto `#rrggbb`; si no es válido, el color de respaldo.
fn rgb_de(texto: &str, respaldo: egui::Color32) -> [u8; 3] {
    let c = super::tema::color_de_texto(texto).unwrap_or(respaldo);
    [c.r(), c.g(), c.b()]
}

fn colores_vacios(c: &crate::configuracion::Colores) -> bool {
    c.fondo.is_empty() && c.texto.is_empty() && c.primario.is_empty() && c.ansi.is_empty()
}

/// Casilla «cambiar» más botón de color para un campo `#rrggbb` opcional.
fn selector_de_color(ui: &mut egui::Ui, campo: &mut String, base: egui::Color32) {
    ui.horizontal(|ui| {
        let mut activo = !campo.is_empty();
        if ui.checkbox(&mut activo, "Cambiar").changed() {
            *campo = if activo { hex_de(base) } else { String::new() };
        }
        if activo {
            let mut rgb = rgb_de(campo, base);
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                *campo = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
            }
            ui.weak(campo.as_str());
        }
    });
}

fn carpetas_de_fuentes() -> Vec<PathBuf> {
    let mut carpetas = Vec::new();
    if let Some(ruta) = Configuracion::ruta().and_then(|r| r.parent().map(|p| p.join("fuentes"))) {
        carpetas.push(ruta);
    }
    if let Ok(actual) = std::env::current_dir() {
        carpetas.push(actual.join("recursos").join("fuentes"));
    }
    carpetas
}

fn buscar_fuentes() -> Vec<(String, String)> {
    let mut encontradas: Vec<(String, String)> = Vec::new();
    for carpeta in carpetas_de_fuentes() {
        let Ok(entradas) = std::fs::read_dir(carpeta) else {
            continue;
        };
        for entrada in entradas.flatten() {
            let ruta = entrada.path();
            let extension = ruta
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if matches!(extension.as_str(), "ttf" | "otf")
                && let Some(nombre) = ruta.file_stem()
            {
                let ruta = ruta.to_string_lossy().into_owned();
                if !encontradas.iter().any(|(_, r)| *r == ruta) {
                    encontradas.push((nombre.to_string_lossy().into_owned(), ruta));
                }
            }
        }
    }
    encontradas.sort();
    encontradas
}

/// Lo que se guarda de un borrador: sin los argumentos que aún están en blanco.
fn preparar(borrador: &Configuracion) -> Configuracion {
    let mut nueva = borrador.clone();
    for perfil in &mut nueva.perfiles {
        perfil.argumentos.retain(|a| !a.is_empty());
    }
    nueva
}

fn comprobar(nueva: &Configuracion) -> Result<(), String> {
    for perfil in &nueva.perfiles {
        if !perfil.color.is_empty() && !super::es_color_valido(&perfil.color) {
            return Err(format!(
                "El color del perfil «{}» debe ser #rrggbb.",
                perfil.nombre
            ));
        }
    }
    atajos::validar(&nueva.atajos)
}

impl Ajustes {
    /// Empieza a editar una copia de la configuración vigente.
    pub fn abrir(&mut self, actual: &Configuracion) {
        self.inicial = actual.clone();
        self.tomar(actual);
        self.mensaje = None;
        self.fuentes = buscar_fuentes();
        self.falta_powershell = falta_powershell_7();
    }

    fn tomar(&mut self, actual: &Configuracion) {
        self.borrador = actual.clone();
        self.guardada = actual.clone();
        self.visto = actual.clone();
        self.cambiado = None;
    }

    /// Dibuja la pestaña de ajustes dentro de `ui`. `actual` es la configuración vigente.
    pub fn mostrar(&mut self, ui: &mut egui::Ui, actual: &Configuracion) -> Option<Resultado> {
        let mut resultado = None;
        // Cambió desde fuera (el zoom con el teclado): sin esto, lo próximo que se guarde lo desharía.
        if *actual != self.guardada && preparar(&self.borrador) == self.guardada {
            self.tomar(actual);
        }

        egui::Panel::bottom("ajustes_pie").show(ui, |ui| {
            ui.add_space(6.0);
            if let Some(mensaje) = &self.mensaje {
                ui.colored_label(ui.visuals().error_fg_color, mensaje);
            }
            ui.horizontal(|ui| {
                let hay_cambios = self.borrador != self.inicial;
                if ui
                    .add_enabled(hay_cambios, egui::Button::new("Deshacer cambios"))
                    .on_hover_text("Vuelve a como estaba al abrir esta pestaña")
                    .clicked()
                {
                    self.borrador = self.inicial.clone();
                }
                ui.weak("Los cambios se guardan y se aplican solos.");
            });
            ui.add_space(6.0);
        });

        egui::Panel::left("ajustes_secciones")
            .exact_size(170.0)
            .resizable(false)
            .show(ui, |ui| {
                ui.add_space(8.0);
                for (seccion, nombre) in Seccion::TODAS {
                    if ui
                        .selectable_label(self.seccion == seccion, nombre)
                        .clicked()
                    {
                        self.seccion = seccion;
                    }
                }
            });

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(8.0);
                    match self.seccion {
                        Seccion::Apariencia => self.apariencia(ui),
                        Seccion::Terminal => self.terminal(ui),
                        Seccion::Perfiles => self.perfiles(ui),
                        Seccion::Atajos => self.atajos(ui),
                        Seccion::Avanzado => {
                            if let Some(r) = self.avanzado(ui) {
                                resultado = Some(r);
                            }
                        }
                    }
                });
        });
        resultado.or_else(|| self.guardar_solo(ui.ctx()))
    }

    /// Guarda el borrador cuando el usuario hace una pausa: no con cada letra ni a mitad de un
    /// arrastre.
    fn guardar_solo(&mut self, ctx: &egui::Context) -> Option<Resultado> {
        if self.borrador != self.visto {
            self.visto = self.borrador.clone();
            self.cambiado = Some(Instant::now());
        }
        let cambiado = self.cambiado?;
        if cambiado.elapsed() < PAUSA || ctx.input(|i| i.pointer.any_down()) {
            ctx.request_repaint_after(PAUSA);
            return None;
        }
        self.guardar_pendiente()
            .map(|nueva| Resultado::Guardada(Box::new(nueva)))
    }

    /// Hay un cambio que espera la pausa para guardarse.
    pub fn hay_pendiente(&self) -> bool {
        self.cambiado.is_some()
    }

    /// Escribe ya lo que falte guardar y devuelve la configuración nueva. Si algo no es válido, lo
    /// dice y no guarda.
    pub fn guardar_pendiente(&mut self) -> Option<Configuracion> {
        self.cambiado = None;
        let nueva = preparar(&self.borrador);
        if nueva == self.guardada {
            self.mensaje = None;
            return None;
        }
        match comprobar(&nueva).and_then(|()| nueva.guardar()) {
            Ok(()) => {
                self.mensaje = None;
                self.guardada = nueva.clone();
                Some(nueva)
            }
            Err(error) => {
                self.mensaje = Some(format!("Sin guardar. {error}"));
                None
            }
        }
    }

    fn apariencia(&mut self, ui: &mut egui::Ui) {
        ui.heading("Apariencia");
        ui.add_space(8.0);
        egui::Grid::new("apariencia")
            .num_columns(2)
            .spacing([24.0, 12.0])
            .show(ui, |ui| {
                ui.label("Esquema de colores");
                egui::ComboBox::from_id_salt("esquema")
                    .selected_text(self.borrador.esquema.clone())
                    .show_ui(ui, |ui| {
                        for nombre in super::tema::nombres_de_esquemas() {
                            ui.selectable_value(
                                &mut self.borrador.esquema,
                                nombre.to_owned(),
                                nombre,
                            );
                        }
                    });
                ui.end_row();

                ui.label("Tema");
                ui.add_enabled_ui(self.borrador.esquema == "krust", |ui| {
                    ui.horizontal(|ui| {
                        for (valor, nombre) in [
                            (Tema::Sistema, "Sistema"),
                            (Tema::Oscuro, "Oscuro"),
                            (Tema::Claro, "Claro"),
                        ] {
                            ui.selectable_value(&mut self.borrador.tema, valor, nombre);
                        }
                    });
                });
                ui.end_row();

                ui.label("Fuente");
                let elegida = self
                    .fuentes
                    .iter()
                    .find(|(_, ruta)| *ruta == self.borrador.fuente)
                    .map(|(nombre, _)| nombre.clone())
                    .unwrap_or_else(|| {
                        if self.borrador.fuente.is_empty() {
                            "Incluida".to_owned()
                        } else {
                            self.borrador.fuente.clone()
                        }
                    });
                egui::ComboBox::from_id_salt("fuente")
                    .selected_text(elegida)
                    .width(320.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.borrador.fuente, String::new(), "Incluida");
                        for (nombre, ruta) in &self.fuentes {
                            ui.selectable_value(&mut self.borrador.fuente, ruta.clone(), nombre);
                        }
                    });
                ui.end_row();

                ui.label("Archivo de fuente");
                ui.add(
                    egui::TextEdit::singleline(&mut self.borrador.fuente)
                        .hint_text("Ruta a un .ttf u .otf monoespaciado")
                        .desired_width(320.0),
                );
                ui.end_row();

                ui.label("Tamaño de fuente");
                ui.add(
                    egui::Slider::new(&mut self.borrador.tamano_fuente, 8.0..=48.0).step_by(1.0),
                );
                ui.end_row();

                ui.label("Cursor");
                ui.horizontal(|ui| {
                    for (valor, nombre) in [
                        (FormaCursor::Bloque, "Bloque"),
                        (FormaCursor::Barra, "Barra"),
                        (FormaCursor::Subrayado, "Subrayado"),
                    ] {
                        ui.selectable_value(&mut self.borrador.cursor_forma, valor, nombre);
                    }
                    ui.checkbox(&mut self.borrador.cursor_parpadeo, "Parpadeo");
                });
                ui.end_row();

                ui.label("Margen");
                ui.add(egui::Slider::new(&mut self.borrador.margen, 0.0..=64.0).step_by(2.0));
                ui.end_row();

                ui.label("Interlineado");
                ui.add(egui::Slider::new(&mut self.borrador.interlineado, 1.0..=2.5).step_by(0.05));
                ui.end_row();

                ui.label("Pestañas");
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.borrador.ancho_pestanas,
                        AnchoPestanas::Dinamico,
                        "Dinámico",
                    );
                    ui.selectable_value(
                        &mut self.borrador.ancho_pestanas,
                        AnchoPestanas::Fijo,
                        "Fijo",
                    );
                    ui.add_enabled(
                        self.borrador.ancho_pestanas == AnchoPestanas::Fijo,
                        egui::Slider::new(&mut self.borrador.ancho_pestana, 80.0..=400.0)
                            .step_by(10.0)
                            .suffix(" px"),
                    );
                });
                ui.end_row();
            });
        ui.add_space(12.0);
        let carpeta = carpetas_de_fuentes()
            .first()
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_default();
        ui.weak(format!(
            "Las fuentes .ttf/.otf que pongas en «{carpeta}» o en recursos/fuentes aparecen en la lista. \
             Para los prompts con iconos usa una Nerd Font."
        ));
        ui.add_space(12.0);
        self.colores_propios(ui);
    }

    /// Cambios de color sueltos encima del esquema elegido: fondo, texto, acento y los 16 ANSI.
    fn colores_propios(&mut self, ui: &mut egui::Ui) {
        const NOMBRES: [&str; 8] = [
            "negro", "rojo", "verde", "amarillo", "azul", "magenta", "cian", "blanco",
        ];
        let claro = self.borrador.tema == Tema::Claro;
        let (fondo, texto, acento, ansi) = super::tema::colores_base(&self.borrador.esquema, claro);
        let colores = &mut self.borrador.colores;
        egui::CollapsingHeader::new("Colores propios")
            .default_open(!colores_vacios(colores))
            .show(ui, |ui| {
                ui.weak(
                    "Se aplican encima del esquema elegido. Sin marcar, se usa el del esquema.",
                );
                ui.add_space(4.0);
                egui::Grid::new("colores_propios")
                    .num_columns(2)
                    .spacing([24.0, 8.0])
                    .show(ui, |ui| {
                        for (etiqueta, campo, base) in [
                            ("Fondo", &mut colores.fondo, fondo),
                            ("Texto", &mut colores.texto, texto),
                            ("Acento", &mut colores.primario, acento),
                        ] {
                            ui.label(etiqueta);
                            selector_de_color(ui, campo, base);
                            ui.end_row();
                        }
                    });
                ui.add_space(8.0);
                let mut propios = colores.ansi.len() == 16;
                if ui
                    .checkbox(&mut propios, "Cambiar los 16 colores ANSI")
                    .changed()
                {
                    colores.ansi = if propios {
                        ansi.iter().map(|c| hex_de(*c)).collect()
                    } else {
                        Vec::new()
                    };
                }
                if colores.ansi.len() == 16 {
                    egui::Grid::new("colores_ansi")
                        .spacing([8.0, 8.0])
                        .show(ui, |ui| {
                            for (i, campo) in colores.ansi.iter_mut().enumerate() {
                                let mut rgb = rgb_de(campo, ansi[i]);
                                let nombre = if i < 8 {
                                    NOMBRES[i].to_owned()
                                } else {
                                    format!("{} brillante", NOMBRES[i - 8])
                                };
                                if ui
                                    .color_edit_button_srgb(&mut rgb)
                                    .on_hover_text(nombre)
                                    .changed()
                                {
                                    *campo = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
                                }
                                if i % 8 == 7 {
                                    ui.end_row();
                                }
                            }
                        });
                }
                ui.add_space(8.0);
                if ui
                    .add_enabled(
                        !colores_vacios(colores),
                        egui::Button::new("Quitar todos los cambios"),
                    )
                    .clicked()
                {
                    *colores = Default::default();
                }
                ui.weak("Los cambios se ven al guardar.");
            });
    }

    fn terminal(&mut self, ui: &mut egui::Ui) {
        ui.heading("Terminal");
        ui.add_space(8.0);
        egui::Grid::new("terminal")
            .num_columns(2)
            .spacing([24.0, 12.0])
            .show(ui, |ui| {
                ui.label("Perfil predeterminado");
                egui::ComboBox::from_id_salt("perfil")
                    .selected_text(self.borrador.perfil_por_defecto().nombre)
                    .show_ui(ui, |ui| {
                        for perfil in self.borrador.perfiles_disponibles() {
                            ui.selectable_value(
                                &mut self.borrador.perfil_predeterminado,
                                perfil.nombre.clone(),
                                perfil.nombre,
                            );
                        }
                    });
                ui.end_row();

                ui.label("Shell suelto");
                ui.add(
                    egui::TextEdit::singleline(&mut self.borrador.shell)
                        .hint_text("Vacío: el del sistema (solo si no hay perfiles propios)")
                        .desired_width(320.0),
                );
                ui.end_row();

                ui.label("Hosts de SSH");
                ui.checkbox(
                    &mut self.borrador.ssh_desde_config,
                    "Ofrecer los de ~/.ssh/config como perfiles",
                );
                ui.end_row();

                ui.label("Integración con el shell");
                ui.checkbox(
                    &mut self.borrador.integracion_shell,
                    "Mostrar la carpeta actual en la pestaña",
                );
                ui.end_row();

                ui.label("Cierre");
                ui.checkbox(
                    &mut self.borrador.confirmar_cierre,
                    "Confirmar si hay algo en uso",
                );
                ui.end_row();

                ui.label("Al abrir");
                ui.checkbox(
                    &mut self.borrador.restaurar_sesion,
                    "Recuperar las pestañas y carpetas de la vez anterior",
                );
                ui.end_row();

                ui.label("Portapapeles");
                ui.checkbox(
                    &mut self.borrador.permitir_osc52,
                    "Dejar que los programas copien (OSC 52)",
                );
                ui.end_row();

                ui.label("Editor de rutas");
                ui.add(
                    egui::TextEdit::singleline(&mut self.borrador.editor)
                        .hint_text("code.cmd -g {archivo}:{linea}:{columna}")
                        .desired_width(320.0),
                );
                ui.end_row();

                ui.label("Panel lateral");
                ui.checkbox(
                    &mut self.borrador.panel_lateral,
                    "Mostrarlo al iniciar (Ctrl+Mayús+B lo alterna)",
                );
                ui.end_row();

                ui.label("Cambio de ancho");
                ui.checkbox(
                    &mut self.borrador.reflujo_lineas,
                    "Volver a repartir las líneas largas",
                );
                ui.end_row();

                ui.label("Líneas de historial");
                ui.add(
                    egui::DragValue::new(&mut self.borrador.lineas_historial)
                        .range(0..=1_000_000)
                        .speed(100),
                );
                ui.end_row();
            });
        ui.add_space(12.0);
        ui.weak("El perfil, la integración y el historial se aplican a los paneles nuevos.");
        if self.falta_powershell {
            ui.add_space(16.0);
            ui.heading("Se recomienda PowerShell 7");
            ui.add_space(4.0);
            ui.label("No está instalado en este equipo. Ejecuta esta orden y reinicia Krust:");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.monospace(INSTALAR_POWERSHELL);
                if ui.button("Copiar").clicked() {
                    ui.ctx().copy_text(INSTALAR_POWERSHELL.to_owned());
                }
            });
        }
    }

    fn perfiles(&mut self, ui: &mut egui::Ui) {
        ui.heading("Perfiles");
        ui.add_space(8.0);
        if self.borrador.perfiles.is_empty() {
            ui.label("Ahora se usan los perfiles detectados en este equipo:");
            ui.add_space(4.0);
            for perfil in self.borrador.perfiles_disponibles() {
                ui.label(format!("•  {}", perfil.nombre));
            }
            ui.add_space(8.0);
            if ui.button("Personalizar perfiles").clicked() {
                self.borrador.perfiles = self.borrador.perfiles_disponibles();
            }
            return;
        }

        let mut quitar = None;
        let mut mover: Option<(usize, isize)> = None;
        let total = self.borrador.perfiles.len();
        for (i, perfil) in self.borrador.perfiles.iter_mut().enumerate() {
            let titulo = if perfil.nombre.is_empty() {
                "(sin nombre)".to_owned()
            } else {
                perfil.nombre.clone()
            };
            egui::CollapsingHeader::new(titulo)
                .id_salt(("perfil_ajustes", i))
                .show(ui, |ui| {
                    egui::Grid::new(("perfil_campos", i))
                        .num_columns(2)
                        .spacing([16.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("Nombre");
                            ui.text_edit_singleline(&mut perfil.nombre);
                            ui.end_row();
                            ui.label("Programa");
                            ui.add(
                                egui::TextEdit::singleline(&mut perfil.programa)
                                    .hint_text("pwsh.exe, ssh, C:/ruta/shell.exe…")
                                    .desired_width(320.0),
                            );
                            ui.end_row();
                            ui.label("Argumentos");
                            let mut texto = perfil.argumentos.join("\n");
                            if ui
                                .add(
                                    egui::TextEdit::multiline(&mut texto)
                                        .hint_text("Uno por línea")
                                        .desired_rows(2)
                                        .desired_width(320.0),
                                )
                                .changed()
                            {
                                perfil.argumentos = texto.split('\n').map(str::to_owned).collect();
                            }
                            ui.end_row();
                            ui.label("Carpeta inicial");
                            ui.add(
                                egui::TextEdit::singleline(&mut perfil.directorio)
                                    .hint_text("Vacío: carpeta personal")
                                    .desired_width(320.0),
                            );
                            ui.end_row();
                            ui.label("Color de pestaña");
                            ui.add(
                                egui::TextEdit::singleline(&mut perfil.color)
                                    .hint_text("#rrggbb, vacío: ninguno")
                                    .desired_width(160.0),
                            );
                            ui.end_row();
                        });
                    ui.horizontal(|ui| {
                        if ui.add_enabled(i > 0, egui::Button::new("Subir")).clicked() {
                            mover = Some((i, -1));
                        }
                        if ui
                            .add_enabled(i + 1 < total, egui::Button::new("Bajar"))
                            .clicked()
                        {
                            mover = Some((i, 1));
                        }
                        if ui.button("Quitar").clicked() {
                            quitar = Some(i);
                        }
                    });
                });
        }
        if let Some(i) = quitar {
            self.borrador.perfiles.remove(i);
        }
        if let Some((i, paso)) = mover {
            self.borrador.perfiles.swap(i, (i as isize + paso) as usize);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Añadir perfil").clicked() {
                self.borrador.perfiles.push(Perfil {
                    nombre: "Nuevo perfil".to_owned(),
                    ..Perfil::default()
                });
            }
            if ui.button("Volver a los detectados").clicked() {
                self.borrador.perfiles.clear();
            }
        });
        ui.add_space(8.0);
        ui.weak("Los primeros nueve se abren con Ctrl+Mayús+1…9.");
    }

    fn atajos(&mut self, ui: &mut egui::Ui) {
        ui.heading("Atajos de teclado");
        ui.add_space(8.0);
        egui::Grid::new("lista_atajos")
            .num_columns(3)
            .spacing([24.0, 6.0])
            .striped(true)
            .show(ui, |ui| {
                for (nombre, defecto) in atajos::de_fabrica() {
                    ui.label(nombre);
                    let mut texto = self
                        .borrador
                        .atajos
                        .get(nombre)
                        .cloned()
                        .unwrap_or_else(|| defecto.to_owned());
                    let cambio = ui
                        .add_sized(
                            [220.0, 22.0],
                            egui::TextEdit::singleline(&mut texto).hint_text("sin asignar"),
                        )
                        .changed();
                    if cambio {
                        if texto.trim() == defecto {
                            self.borrador.atajos.remove(nombre);
                        } else {
                            self.borrador
                                .atajos
                                .insert(nombre.to_owned(), texto.clone());
                        }
                    }
                    match atajos::parsear(&texto) {
                        Err(error) if !texto.trim().is_empty() => {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                        _ => {
                            ui.label("");
                        }
                    }
                    ui.end_row();
                }
            });
        ui.add_space(8.0);
        if ui.button("Restablecer todos").clicked() {
            self.borrador.atajos.clear();
        }
        ui.add_space(4.0);
        ui.weak(
            "Escribe por ejemplo ctrl+shift+t o alt+izquierda. Hace falta ctrl o alt; \
             vacío deja la acción sin atajo.",
        );
    }

    fn avanzado(&mut self, ui: &mut egui::Ui) -> Option<Resultado> {
        let mut resultado = None;
        ui.heading("Avanzado");
        ui.add_space(8.0);
        if let Some(ruta) = Configuracion::ruta() {
            ui.label(format!("Archivo: {}", ruta.display()));
        }
        ui.horizontal(|ui| {
            if ui.button("Abrir config.toml").clicked()
                && let Err(error) = Configuracion::abrir_en_editor()
            {
                self.mensaje = Some(error);
            }
            if ui.button("Recargar desde el archivo").clicked() {
                resultado = Some(Resultado::Recargar);
            }
        });
        ui.add_space(16.0);
        ui.heading("Prompt con estilo (Starship)");
        ui.add_space(4.0);
        ui.label(
            "Starship da un prompt tipo Powerlevel10k en PowerShell, cmd, bash y zsh. \
             Instálalo y usa una Nerd Font (elígela en Apariencia):",
        );
        ui.add_space(4.0);
        for linea in [
            "winget install Starship.Starship",
            "Add-Content $PROFILE 'Invoke-Expression (&starship init powershell)'",
            "starship preset nerd-font-symbols -o ~/.config/starship.toml",
        ] {
            ui.monospace(linea);
        }
        ui.add_space(4.0);
        ui.weak("Krust no toca tu $PROFILE: esas líneas las ejecutas tú.");
        resultado
    }
}
