//! Ajustes como pestaña: secciones a la izquierda y las opciones a la derecha. Editan una
//! copia de la configuración, que se escribe y se aplica sola tras cada cambio.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui;
use egui_phosphor::regular as iconos;

mod prompt;

use super::atajos;
use super::botones::Boton;
use super::buscar_ajuste::{self, Opcion, Seccion, etiqueta, marcar, titulo};
use super::consulta::Consulta;
use super::enlaces;
use super::fuentes::{self, Fuente};
use super::tema;
use super::vista_terminal::indexado;
use crate::actualizaciones::{self, Estado, Version};
use crate::configuracion::{
    AbrirArchivos, AbrirPerfiles, AnchoPestanas, Botones, Colores, Conexion, Configuracion,
    INSTALAR_POWERSHELL, Indicadores, MAX_AVISO, MAX_HISTORIAL, PERSONALIZADO, Palabra, Perfil,
    QuitarAvisos, TamanoInterfaz, Tema, VistaLateral, falta_powershell_7,
};
use crate::terminal::grilla::FormaCursor;

/// Pausa sin cambios tras la que se guarda.
const PAUSA: Duration = Duration::from_millis(400);
/// Cambios que se pueden deshacer.
const CAMBIOS_QUE_SE_RECUERDAN: usize = 50;
/// Cada cuánto se mira si `config.toml` cambió por fuera.
const VIGILANCIA: Duration = Duration::from_secs(1);
/// Ancho de los campos de texto.
pub const ANCHO: f32 = 340.0;

/// Lo que el usuario pidió en la pestaña de ajustes.
pub enum Resultado {
    /// Cambió algo: esta es la configuración nueva, ya escrita en el archivo.
    Guardada(Box<Configuracion>),
    /// Hay que leer de nuevo el archivo.
    Recargar,
    /// Abrir el diálogo de la versión nueva.
    Actualizar,
    /// Mostrar una notificación de prueba.
    ProbarAviso,
    /// Abrir el diálogo de una conexión nueva.
    Conexion(super::servidores::Orden),
}

/// Problemas de un perfil que no impiden guardarlo.
#[derive(Default, Clone)]
struct Revision {
    nombre: Option<&'static str>,
    programa: Option<&'static str>,
    carpeta: Option<&'static str>,
}

#[derive(Default)]
pub struct Ajustes {
    /// Lo escrito en «Buscar opción».
    filtro: String,
    borrador: Configuracion,
    /// Lo guardado antes de cada cambio, del más antiguo al más reciente.
    historial: Vec<Configuracion>,
    /// Lo que se está por guardar viene de «Deshacer»: no es un cambio más.
    deshaciendo: bool,
    /// Qué hizo el último botón («Perfil quitado»), y el que se acaba de pulsar.
    hecho: Option<String>,
    por_decir: Option<String>,
    /// Lo último que se guardó.
    guardada: Configuracion,
    /// El borrador en el cuadro anterior, y cuándo cambió si aún no se guarda.
    visto: Configuracion,
    cambiado: Option<Instant>,
    mensaje: Option<String>,
    seccion: Seccion,
    fuentes: Vec<Fuente>,
    /// Búsqueda de fuentes en marcha.
    buscando: Option<Receiver<Vec<Fuente>>>,
    /// Ruta escrita para añadir una fuente, y qué pasó al intentarlo.
    otra_fuente: String,
    error_de_fuente: Option<String>,
    /// Recomendar que se instale PowerShell 7.
    falta_powershell: bool,
    /// Pasos de Starship ya hechos: instalado, activado en PowerShell 7 y con un estilo.
    starship: [bool; 3],
    /// Perfiles que se ofrecerían con el borrador, y la revisión de los propios. Se calculan al
    /// cambiar algo, porque consultan el disco.
    disponibles: Vec<Perfil>,
    del_equipo: Vec<Perfil>,
    predeterminado: String,
    revision: Vec<Revision>,
    /// Editores que hay en el equipo, y si se eligió escribir el comando de otro.
    editores: Option<Consulta<Vec<enlaces::Editor>>>,
    otro_editor: bool,
    /// Puertos serie de este equipo, si ya se buscaron.
    puertos: Option<Vec<String>>,
    /// Identidad de cada perfil, para que al moverlo siga abierto el mismo.
    claves: Vec<u64>,
    /// Los que se mostraron como propios: a medio escribir, su nombre puede ser el de uno del equipo.
    propios: HashSet<u64>,
    siguiente_clave: u64,
    /// Perfil que se pidió ver desde el panel lateral.
    por_ver: Option<String>,
    /// Perfil recién añadido, que se muestra abierto.
    recien_creado: Option<u64>,
    /// Acción cuyo atajo se está grabando, y por qué no valió lo último que se pulsó.
    grabando: Option<&'static str>,
    error_de_atajo: Option<String>,
    /// Fecha de `config.toml` en la última lectura o escritura, y cuándo se miró.
    fecha: Option<SystemTime>,
    mirado: Option<Instant>,
}

/// `#rrggbb` de un color.
fn hex_de(c: egui::Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// RGB de un texto `#rrggbb`; si no es válido, el color de respaldo.
fn rgb_de(texto: &str, respaldo: egui::Color32) -> [u8; 3] {
    let c = super::tema::color_de_texto(texto).unwrap_or(respaldo);
    [c.r(), c.g(), c.b()]
}

/// Sin contar el acento, que se elige aparte.
fn colores_vacios(c: &Colores) -> bool {
    c.fondo.is_empty() && c.texto.is_empty() && c.ansi.is_empty()
}

/// Casilla «cambiar» más botón de color para un campo `#rrggbb` opcional.
pub fn selector_de_color(ui: &mut egui::Ui, campo: &mut String, base: egui::Color32) {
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

/// Las que se resaltan además de las de Krust, cada una con su color.
fn palabras_propias(ui: &mut egui::Ui, palabras: &mut Vec<Palabra>) {
    let acento = tema::paleta_actual(ui.ctx()).primario;
    let mut quitar = None;
    for (i, palabra) in palabras.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                let campo = tema::campo(&mut palabra.texto).hint_text("Palabra o frase");
                ui.add(campo.desired_width(220.0));
                let mut rgb = rgb_de(&palabra.color, acento);
                let color = ui.color_edit_button_srgb(&mut rgb);
                if color.on_hover_text("Color").changed() {
                    palabra.color = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
                }
                let boton = Boton::nuevo(iconos::TRASH, "Quitar").angosto(true);
                if boton.mostrar(ui).clicked() {
                    quitar = Some(i);
                }
            });
        });
    }
    if let Some(i) = quitar {
        palabras.remove(i);
    }
    if Boton::nuevo(iconos::PLUS, "Agregar palabra")
        .mostrar(ui)
        .clicked()
    {
        palabras.push(Palabra::default());
    }
}

/// Un color para elegir, con una marca si es el elegido.
fn muestra_de_color(ui: &mut egui::Ui, color: egui::Color32, elegido: bool, nombre: &str) -> bool {
    let lado = ui.spacing().interact_size.y;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(lado, lado), egui::Sense::click());
    let radio = lado * 0.34;
    if elegido || resp.hovered() || resp.has_focus() {
        let trazo = egui::Stroke::new(2.0, ui.visuals().text_color());
        ui.painter()
            .circle_stroke(rect.center(), radio + 3.0, trazo);
    }
    ui.painter().circle_filled(rect.center(), radio, color);
    if elegido {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            iconos::CHECK,
            tema::letra(ui, 12.0),
            tema::color_encima(color),
        );
    }
    resp.on_hover_text(nombre).clicked()
}

/// Fila de colores: el de no elegir ninguno, los de la lista y uno libre.
fn elegir_color(ui: &mut egui::Ui, campo: &mut String, vacio: egui::Color32, nombre_vacio: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let de_la_lista = campo.is_empty()
            || tema::ACENTOS
                .iter()
                .any(|a| a.1.eq_ignore_ascii_case(campo));
        if muestra_de_color(ui, vacio, campo.is_empty(), nombre_vacio) {
            campo.clear();
        }
        for (nombre, hex) in tema::ACENTOS {
            let color = tema::color_de_texto(hex).unwrap_or(vacio);
            if muestra_de_color(ui, color, campo.eq_ignore_ascii_case(hex), nombre) {
                *campo = hex.to_owned();
            }
        }
        ui.add_space(8.0);
        let mut rgb = rgb_de(campo, vacio);
        if ui
            .color_edit_button_srgb(&mut rgb)
            .on_hover_text("Otro color")
            .changed()
        {
            *campo = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
        }
        if !de_la_lista {
            ui.weak(campo.as_str());
        }
    });
}

/// Lista de editores. `true` si hay que escribir el comando: se eligió «Otro…» o el guardado no es de
/// ninguno de la lista.
fn elegir_editor(
    ui: &mut egui::Ui,
    comando: &mut String,
    otro: &mut bool,
    editores: &[enlaces::Editor],
) -> bool {
    const DEL_SISTEMA: &str = "El programa del sistema";
    const OTRO: &str = "Otro…";
    let actual = editores.iter().find(|e| e.es_el_de(comando));
    let texto = if *otro {
        OTRO
    } else if comando.trim().is_empty() {
        DEL_SISTEMA
    } else {
        actual.map_or(OTRO, |e| e.nombre)
    };
    let mut elegido = texto;
    egui::ComboBox::from_id_salt("editor")
        .width(ANCHO)
        .selected_text(texto)
        .show_ui(ui, |ui| {
            let nombres = editores.iter().map(|e| e.nombre);
            for nombre in [DEL_SISTEMA].into_iter().chain(nombres).chain([OTRO]) {
                ui.selectable_value(&mut elegido, nombre, nombre);
            }
        });
    if elegido != texto {
        *otro = elegido == OTRO;
        if let Some(editor) = editores.iter().find(|e| e.nombre == elegido) {
            *comando = editor.comando();
        } else if elegido == DEL_SISTEMA {
            comando.clear();
        }
    }
    elegido == OTRO
}

/// Lo que se guarda de un borrador: sin los argumentos que aún están en blanco.
fn preparar(borrador: &Configuracion) -> Configuracion {
    let mut nueva = borrador.clone();
    for perfil in &mut nueva.perfiles {
        perfil.argumentos.retain(|a| !a.is_empty());
    }
    nueva
}

fn fecha_del_archivo() -> Option<SystemTime> {
    std::fs::metadata(Configuracion::ruta()?)
        .ok()?
        .modified()
        .ok()
}

/// El programa de un perfil existe: como ruta, o como nombre en el PATH.
fn existe_programa(programa: &str) -> bool {
    let ruta = Path::new(programa);
    if enlaces::es_de_red(ruta) {
        // No se consulta otro equipo solo para mostrar un aviso.
        return true;
    }
    let extensiones: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat", ".com"]
    } else {
        &[""]
    };
    extensiones.iter().any(|extension| {
        let nombre = format!("{programa}{extension}");
        if ruta.components().count() > 1 {
            Path::new(&nombre).is_file()
        } else {
            crate::pty::buscar_en_path(&nombre).is_some()
        }
    })
}

/// Shell que inicia sesión en Unix y el archivo, dentro de la carpeta personal, donde se activa
/// Starship.
fn shell_de_unix(sistema: &str, shell: &str) -> (&'static str, &'static str) {
    match shell.rsplit('/').next().unwrap_or_default() {
        "fish" => ("fish", ".config/fish/config.fish"),
        "zsh" => ("zsh", ".zshrc"),
        // En macOS la terminal abre bash como sesión de inicio, que no lee `.bashrc`.
        "bash" if sistema == "macos" => ("bash", ".bash_profile"),
        "bash" => ("bash", ".bashrc"),
        _ if sistema == "macos" => ("zsh", ".zshrc"),
        _ => ("bash", ".bashrc"),
    }
}

/// Qué hacer y con qué orden, según el sistema (`std::env::consts::OS`) y la variable `SHELL`.
fn guia_de_starship(sistema: &str, shell: &str) -> [(String, String); 3] {
    let estilo = "Elegir un estilo con iconos (opcional)".to_owned();
    if sistema == "windows" {
        return [
            (
                "Instalarlo".to_owned(),
                "winget install Starship.Starship".to_owned(),
            ),
            (
                ACTIVAR_FUERA.to_owned(),
                "Add-Content $PROFILE 'Invoke-Expression (&starship init powershell)'".to_owned(),
            ),
            (
                estilo,
                "mkdir -Force $HOME/.config | Out-Null; starship preset nerd-font-symbols -o $HOME/.config/starship.toml".to_owned(),
            ),
        ];
    }
    let (nombre, archivo) = shell_de_unix(sistema, shell);
    let linea = if nombre == "fish" {
        "starship init fish | source".to_owned()
    } else {
        format!("eval \"$(starship init {nombre})\"")
    };
    let (instalar, orden) = if sistema == "macos" {
        ("Instalarlo con Homebrew", "brew install starship")
    } else {
        (
            "Instalarlo (mejor con el paquete de tu distribución, si lo tiene)",
            "curl -sS https://starship.rs/install.sh | sh",
        )
    };
    [
        (instalar.to_owned(), orden.to_owned()),
        (
            format!("Activarlo en {nombre}"),
            format!("echo '{linea}' >> ~/{archivo}"),
        ),
        (
            estilo,
            "mkdir -p ~/.config && starship preset nerd-font-symbols -o ~/.config/starship.toml"
                .to_owned(),
        ),
    ]
}

/// Archivo con el estilo de Starship.
fn estilo_de_starship() -> Option<PathBuf> {
    let casa = dirs::home_dir().filter(|c| !enlaces::es_de_red(c))?;
    Some(casa.join(".config").join("starship.toml"))
}

/// Paso que, en Windows, solo hace falta fuera de Krust.
const ACTIVAR_FUERA: &str = "Activarlo también fuera de Krust, en PowerShell 7 (opcional)";

/// Quita del perfil de PowerShell 7 la línea que activa Starship.
const DESACTIVAR_FUERA: &str =
    "Set-Content $PROFILE (@(Get-Content $PROFILE) -notmatch 'starship init')";

fn pasos_de_starship() -> [bool; 3] {
    let perfiles: Vec<PathBuf> = if cfg!(windows) {
        dirs::document_dir()
            .into_iter()
            .flat_map(|d| {
                ["Microsoft.PowerShell_profile.ps1", "profile.ps1"]
                    .map(|n| d.join("PowerShell").join(n))
            })
            .collect()
    } else {
        let shell = std::env::var("SHELL").unwrap_or_default();
        let (_, archivo) = shell_de_unix(std::env::consts::OS, &shell);
        dirs::home_dir()
            .into_iter()
            .map(|c| c.join(archivo))
            .collect()
    };
    let activado = perfiles
        .iter()
        .filter(|ruta| !enlaces::es_de_red(ruta))
        .filter_map(|ruta| std::fs::read_to_string(ruta).ok())
        .any(|texto| {
            texto
                .lines()
                .any(|l| !l.trim_start().starts_with('#') && l.contains("starship init"))
        });
    let estilo = estilo_de_starship().is_some_and(|ruta| ruta.is_file());
    // Recién instalado no está en el PATH con el que se abrió Krust, pero las pestañas nuevas ya lo
    // encuentran.
    let recien_instalado = std::env::var_os("ProgramFiles")
        .is_some_and(|c| Path::new(&c).join("starship/bin/starship.exe").is_file());
    let instalado = recien_instalado || existe_programa("starship");
    [instalado, activado, estilo]
}

fn revisar(configuracion: &Configuracion) -> Vec<Revision> {
    let perfiles = &configuracion.perfiles;
    perfiles
        .iter()
        .map(|p| {
            let nombre = p.nombre.trim();
            let carpeta = Path::new(p.directorio.trim());
            Revision {
                nombre: if nombre.is_empty() {
                    Some("Ponle un nombre para reconocerlo en el menú.")
                } else if perfiles
                    .iter()
                    .filter(|o| o.nombre.trim().eq_ignore_ascii_case(nombre))
                    .count()
                    > 1
                {
                    Some("Otro perfil tiene este nombre: se abriría el primero.")
                } else if configuracion.servidores.iter().any(|s| s.nombre == nombre) {
                    Some("Un servidor SSH tiene este nombre y dejaría de salir en los menús.")
                } else {
                    None
                },
                programa: (p.conexion == Conexion::Programa
                    && !p.programa.trim().is_empty()
                    && !existe_programa(p.programa.trim()))
                .then_some("No se encuentra este programa."),
                carpeta: (!p.directorio.trim().is_empty()
                    && !enlaces::es_de_red(carpeta)
                    && !carpeta.is_dir())
                .then_some("Esta carpeta no existe: se usará la personal."),
            }
        })
        .collect()
}

fn advertencia(ui: &mut egui::Ui, texto: &str) {
    ui.colored_label(
        ui.visuals().warn_fg_color,
        format!("{}  {texto}", egui_phosphor::regular::WARNING),
    );
}

/// Lo que cambia según el tipo de conexión, y el color.
fn campos_de(
    ui: &mut egui::Ui,
    clave: egui::Id,
    perfil: &mut Perfil,
    revision: &Revision,
    puertos: &mut Option<Vec<String>>,
) {
    match perfil.conexion {
        Conexion::Programa => campos_de_programa(ui, perfil, revision),
        Conexion::Telnet => campos_de_telnet(ui, perfil, false),
        Conexion::Serie => campos_de_serie(ui, clave, perfil, puertos),
    }
    ui.label("Color de pestaña");
    let base = ui.visuals().error_fg_color;
    selector_de_color(ui, &mut perfil.color, base);
    ui.end_row();
}

fn elegir_conexion(ui: &mut egui::Ui, clave: u64, perfil: &mut Perfil) {
    let tipos = [
        (Conexion::Telnet, "Telnet"),
        (Conexion::Serie, "Puerto serie"),
    ];
    let actual = tipos.iter().find(|t| t.0 == perfil.conexion);
    egui::ComboBox::from_id_salt(("perfil_conexion", clave))
        .selected_text(actual.map_or("", |t| t.1))
        .show_ui(ui, |ui| {
            for (tipo, nombre) in tipos {
                ui.selectable_value(&mut perfil.conexion, tipo, nombre);
            }
        });
}

fn campos_de_programa(ui: &mut egui::Ui, perfil: &mut Perfil, revision: &Revision) {
    ui.label("Programa");
    ui.vertical(|ui| {
        ui.add(
            tema::campo(&mut perfil.programa)
                .hint_text("pwsh.exe, ssh, C:/ruta/shell.exe…")
                .desired_width(ANCHO),
        );
        if let Some(texto) = revision.programa {
            advertencia(ui, texto);
        }
    });
    ui.end_row();

    ui.label("Argumentos");
    let mut texto = perfil.argumentos.join("\n");
    if ui
        .add(
            egui::TextEdit::multiline(&mut texto)
                .hint_text("Uno por línea")
                .desired_rows(2)
                .desired_width(ANCHO),
        )
        .changed()
    {
        perfil.argumentos = if texto.is_empty() {
            Vec::new()
        } else {
            texto.split('\n').map(str::to_owned).collect()
        };
    }
    ui.end_row();

    ui.label("Carpeta inicial");
    ui.vertical(|ui| {
        ui.add(
            tema::campo(&mut perfil.directorio)
                .hint_text("Vacío: carpeta personal")
                .desired_width(ANCHO),
        );
        if let Some(texto) = revision.carpeta {
            advertencia(ui, texto);
        }
    });
    ui.end_row();
}

/// `en_dialogo`: se acaba de abrir para escribir el servidor, así que aún no es un error que falte.
pub fn campos_de_telnet(ui: &mut egui::Ui, perfil: &mut Perfil, en_dialogo: bool) {
    tema::etiqueta_de_fila(ui, "Servidor");
    ui.vertical(|ui| {
        let campo = ui.add(
            tema::campo(&mut perfil.destino)
                .hint_text("192.168.1.1")
                .desired_width(ANCHO),
        );
        if en_dialogo {
            tema::enfocar_al_abrir(ui, &campo, &perfil.destino);
        } else if perfil.destino.trim().is_empty() {
            advertencia(ui, "Falta el servidor.");
        }
        advertencia(
            ui,
            "Telnet no cifra: las contraseñas viajan a la vista. Usa SSH si el equipo lo admite.",
        );
    });
    ui.end_row();

    ui.label("Puerto");
    let mut puerto = perfil.puerto_telnet();
    if ui
        .add(egui::DragValue::new(&mut puerto).range(1..=u16::MAX))
        .changed()
    {
        perfil.puerto = puerto;
    }
    ui.end_row();

    tema::etiqueta_de_fila(ui, "Usuario");
    ui.vertical(|ui| {
        ui.add(
            tema::campo(&mut perfil.usuario)
                .hint_text("Opcional")
                .desired_width(ANCHO),
        );
        if !en_dialogo && crate::clave::SE_PUEDE {
            ui.weak("La contraseña se pone en el panel lateral, en «Editar».");
        }
    });
    ui.end_row();
    if !en_dialogo {
        campo_de_retroceso(ui, perfil);
    }
}

pub fn campo_de_retroceso(ui: &mut egui::Ui, perfil: &mut Perfil) {
    ui.label("Retroceso");
    let mut ctrl_h = perfil.envia_ctrl_h();
    let casilla = ui
        .checkbox(&mut ctrl_h, "Enviar Ctrl+H")
        .on_hover_text("Cámbialo si no borra o aparece ^H o ^?. Vale para las conexiones nuevas.");
    if casilla.changed() {
        perfil.retroceso_ctrl_h = Some(ctrl_h);
    }
    ui.end_row();
}

pub fn campos_de_serie(
    ui: &mut egui::Ui,
    clave: egui::Id,
    perfil: &mut Perfil,
    puertos: &mut Option<Vec<String>>,
) {
    /// Las habituales; otra se escribe al lado.
    const VELOCIDADES: [u32; 9] = [
        1_200, 4_800, 9_600, 19_200, 38_400, 57_600, 115_200, 230_400, 921_600,
    ];
    let puertos = puertos.get_or_insert_with(crate::pty::puertos_serie);
    ui.label("Puerto");
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.add(
                tema::campo(&mut perfil.destino)
                    .hint_text(if cfg!(windows) {
                        "COM3"
                    } else {
                        "/dev/ttyUSB0"
                    })
                    .desired_width(ANCHO / 2.0),
            );
            for puerto in puertos.iter() {
                if ui
                    .selectable_label(perfil.destino == *puerto, puerto)
                    .clicked()
                {
                    perfil.destino.clone_from(puerto);
                }
            }
            if ui
                .button(egui_phosphor::regular::ARROW_CLOCKWISE)
                .on_hover_text("Buscar puertos")
                .clicked()
            {
                *puertos = crate::pty::puertos_serie();
            }
        });
        if puertos.is_empty() {
            ui.weak("Ningún puerto conectado.");
        }
    });
    ui.end_row();

    ui.label("Velocidad");
    let mut velocidad = perfil.baudios();
    ui.horizontal(|ui| {
        let texto = if VELOCIDADES.contains(&velocidad) {
            velocidad.to_string()
        } else {
            "Otra".to_owned()
        };
        egui::ComboBox::from_id_salt(("perfil_velocidad", clave))
            .selected_text(texto)
            .show_ui(ui, |ui| {
                for opcion in VELOCIDADES {
                    ui.selectable_value(&mut velocidad, opcion, opcion.to_string());
                }
            });
        let otra = egui::DragValue::new(&mut velocidad).range(50..=12_000_000);
        ui.add(otra.suffix(" baudios"))
            .on_hover_text("Haz clic para escribir otra velocidad");
    });
    if velocidad != perfil.baudios() {
        perfil.velocidad = velocidad;
    }
    ui.end_row();
    campo_de_retroceso(ui, perfil);
}

/// Orden para copiar, con su botón.
fn orden_copiable(ui: &mut egui::Ui, orden: &str) {
    ui.horizontal(|ui| {
        if ui
            .button(egui_phosphor::regular::COPY)
            .on_hover_text("Copiar")
            .clicked()
        {
            ui.ctx().copy_text(orden.to_owned());
        }
        ui.monospace(orden);
    });
}

impl Ajustes {
    /// Empieza a editar una copia de la configuración vigente.
    pub fn abrir(&mut self, actual: &Configuracion) {
        // Cerrar la pestaña no impide deshacer, si nadie más cambió algo.
        if *actual != self.guardada {
            self.historial.clear();
        }
        self.hecho = None;
        self.mensaje = None;
        self.tomar(actual);
        self.falta_powershell = falta_powershell_7();
        self.starship = pasos_de_starship();
        self.grabando = None;
        self.error_de_fuente = None;
        self.buscar_fuentes();
    }

    /// Krust acaba de leer `config.toml`: un cambio posterior del archivo es de otro programa.
    pub fn archivo_leido(&mut self) {
        self.fecha = fecha_del_archivo();
    }

    /// Parte de la configuración que se acaba de leer del archivo, o avisa de su error.
    pub fn recargar(&mut self, actual: &Configuracion, error: Option<String>) {
        self.archivo_leido();
        if error.is_none() {
            self.historial.clear();
            self.tomar(actual);
            self.buscar_fuentes();
        }
        self.mensaje = error.map(|e| format!("No se aplicó config.toml. {e}"));
    }

    /// Se está grabando un atajo: las teclas no deben ejecutar los vigentes.
    pub fn grabando_atajo(&self) -> bool {
        self.grabando.is_some()
    }

    fn tomar(&mut self, actual: &Configuracion) {
        // Las claves van por posición, y desde fuera se pueden quitar perfiles.
        if self.borrador.perfiles != actual.perfiles {
            self.claves.clear();
            self.propios.clear();
        }
        self.borrador = actual.clone();
        self.guardada = actual.clone();
        self.visto = actual.clone();
        self.cambiado = None;
        self.recalcular();
    }

    /// Va a esa opción y la resalta.
    pub fn ver_opcion(&mut self, ctx: &egui::Context, opcion: &Opcion) {
        self.seccion = opcion.seccion;
        self.grabando = None;
        self.filtro.clear();
        buscar_ajuste::llevar_a(ctx, opcion.nombre);
    }

    /// Va a ese perfil y lo despliega.
    pub fn ver_perfil(&mut self, nombre: &str) {
        self.seccion = Seccion::Perfiles;
        self.grabando = None;
        self.filtro.clear();
        self.por_ver = Some(nombre.to_owned());
    }

    fn recalcular(&mut self) {
        self.del_equipo = self.borrador.perfiles_del_equipo();
        self.disponibles = self.borrador.perfiles_disponibles();
        self.revision = revisar(&self.borrador);
        self.predeterminado = self.borrador.perfil_por_defecto().nombre;
    }

    fn buscar_fuentes(&mut self) {
        let (emisor, receptor) = mpsc::channel();
        let actual = self.borrador.fuente.clone();
        std::thread::spawn(move || emisor.send(fuentes::buscar(&actual)));
        self.buscando = Some(receptor);
    }

    /// Dibuja la pestaña de ajustes dentro de `ui`. `actual` es la configuración vigente.
    pub fn mostrar(&mut self, ui: &mut egui::Ui, actual: &Configuracion) -> Option<Resultado> {
        let mut resultado = None;
        // Cambió desde fuera (el zoom con el teclado): sin esto, lo próximo que se guarde lo desharía.
        if *actual != self.guardada && preparar(&self.borrador) == self.guardada {
            // Deshacer también quitaría lo que cambió fuera, como un servidor nuevo.
            self.historial.clear();
            self.tomar(actual);
        }
        if let Some(receptor) = &self.buscando {
            match receptor.try_recv() {
                Ok(lista) => {
                    self.fuentes = lista;
                    self.buscando = None;
                }
                Err(TryRecvError::Empty) => ui.ctx().request_repaint_after(PAUSA / 4),
                Err(TryRecvError::Disconnected) => self.buscando = None,
            }
        }

        egui::Panel::bottom("ajustes_pie").show(ui, |ui| {
            ui.add_space(6.0);
            if let Some(mensaje) = &self.mensaje {
                ui.colored_label(ui.visuals().error_fg_color, mensaje);
            }
            ui.horizontal(|ui| {
                let sin_guardar = preparar(&self.borrador) != self.guardada;
                let puede = (sin_guardar && !self.deshaciendo) || !self.historial.is_empty();
                if Boton::nuevo(iconos::ARROW_U_UP_LEFT, "Deshacer")
                    .puede(puede)
                    .ayuda("Deshace el último cambio; púlsalo otra vez para el anterior")
                    .mostrar(ui)
                    .clicked()
                {
                    self.deshacer(sin_guardar);
                }
                match &self.hecho {
                    Some(hecho) => ui.label(hecho),
                    None => ui.weak("Los cambios se guardan y se aplican solos."),
                };
            });
            ui.add_space(6.0);
        });

        egui::Panel::left("ajustes_secciones")
            .exact_size(170.0)
            .resizable(false)
            .show(ui, |ui| {
                // En una ventana baja no caben todas.
                let lista = egui::ScrollArea::vertical().id_salt("secciones");
                lista.auto_shrink([false, false]).show(ui, |ui| {
                    ui.add_space(8.0);
                    ui.add(
                        tema::campo(&mut self.filtro)
                            .hint_text("Buscar opción")
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(4.0);
                    let sin_filtro = self.filtro.trim().is_empty();
                    for (seccion, nombre) in Seccion::TODAS {
                        if ui
                            .selectable_label(sin_filtro && self.seccion == seccion, nombre)
                            .clicked()
                        {
                            self.seccion = seccion;
                            self.grabando = None;
                            self.filtro.clear();
                        }
                    }
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            if !self.filtro.trim().is_empty() {
                self.encontradas(ui);
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt(("ajustes", self.seccion as u8))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(8.0);
                    match self.seccion {
                        Seccion::Apariencia => self.apariencia(ui),
                        Seccion::Terminal => self.terminal(ui),
                        Seccion::Prompt => self.prompt(ui),
                        Seccion::Comportamiento => {
                            if self.comportamiento(ui) {
                                resultado = Some(Resultado::ProbarAviso);
                            }
                        }
                        Seccion::Perfiles => {
                            if let Some(orden) = self.perfiles(ui) {
                                resultado = Some(Resultado::Conexion(orden));
                            }
                        }
                        Seccion::Atajos => self.atajos(ui),
                        Seccion::Avanzado => {
                            if let Some(r) = self.avanzado(ui) {
                                resultado = Some(r);
                            }
                        }
                    }
                    ui.add_space(16.0);
                });
        });
        resultado
            .or_else(|| self.guardar_solo(ui.ctx()))
            .or_else(|| self.vigilar_archivo(ui.ctx()))
    }

    /// Las opciones que coinciden con el filtro. Un clic lleva a la opción.
    fn encontradas(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.heading("Resultados");
        ui.add_space(8.0);
        let mut elegida = None;
        let lista = egui::ScrollArea::vertical().id_salt("resultados");
        lista.auto_shrink([false, false]).show(ui, |ui| {
            let mut hay = false;
            for opcion in buscar_ajuste::buscar(&self.filtro) {
                hay = true;
                let texto = format!("{}  ›  {}", opcion.seccion.nombre(), opcion.nombre);
                if ui.selectable_label(false, texto).clicked() {
                    elegida = Some(opcion);
                }
            }
            if !hay {
                ui.weak("Ninguna opción coincide.");
            }
        });
        if let Some(opcion) = elegida {
            self.ver_opcion(ui.ctx(), opcion);
        }
    }

    /// Pide recargar si otro programa cambió `config.toml`: si no, el próximo guardado lo pisaría.
    fn vigilar_archivo(&mut self, ctx: &egui::Context) -> Option<Resultado> {
        ctx.request_repaint_after(VIGILANCIA);
        if self.cambiado.is_some() || self.mirado.is_some_and(|m| m.elapsed() < VIGILANCIA) {
            return None;
        }
        self.mirado = Some(Instant::now());
        if self.seccion == Seccion::Prompt {
            self.starship = pasos_de_starship();
        }
        let fecha = fecha_del_archivo();
        (fecha.is_some() && fecha != self.fecha).then_some(Resultado::Recargar)
    }

    /// Guarda el borrador cuando el usuario hace una pausa: no con cada letra ni a mitad de un
    /// arrastre.
    fn guardar_solo(&mut self, ctx: &egui::Context) -> Option<Resultado> {
        if self.borrador != self.visto {
            self.visto = self.borrador.clone();
            self.cambiado = Some(Instant::now());
            self.hecho = self.por_decir.take();
            self.recalcular();
        }
        let cambiado = self.cambiado?;
        if cambiado.elapsed() < PAUSA || ctx.input(|i| i.pointer.any_down()) {
            ctx.request_repaint_after(PAUSA);
            return None;
        }
        self.guardar_pendiente()
            .map(|nueva| Resultado::Guardada(Box::new(nueva)))
    }

    fn deshacer(&mut self, sin_guardar: bool) {
        // Si lo que falta guardar es de «Deshacer», otro clic sigue con el cambio anterior.
        if sin_guardar && !self.deshaciendo {
            self.borrador = self.guardada.clone();
        } else if let Some(anterior) = self.historial.pop() {
            self.borrador = anterior;
            self.deshaciendo = true;
        }
        self.claves.clear();
        self.propios.clear();
        self.por_decir = Some("Cambio deshecho.".to_owned());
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
            self.deshaciendo = false;
            self.mensaje = None;
            return None;
        }
        match atajos::validar(&nueva.atajos).and_then(|()| nueva.guardar()) {
            Ok(()) => {
                self.mensaje = None;
                self.fecha = fecha_del_archivo();
                let anterior = std::mem::replace(&mut self.guardada, nueva.clone());
                if !std::mem::take(&mut self.deshaciendo) {
                    if self.historial.len() >= CAMBIOS_QUE_SE_RECUERDAN {
                        self.historial.remove(0);
                    }
                    self.historial.push(anterior);
                }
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
        self.muestra(ui);
        ui.add_space(12.0);
        egui::Grid::new("apariencia")
            .num_columns(2)
            .spacing([24.0, 12.0])
            .show(ui, |ui| {
                etiqueta(ui, "Esquema de colores");
                egui::ComboBox::from_id_salt("esquema")
                    .selected_text(self.borrador.esquema.clone())
                    .show_ui(ui, |ui| {
                        for nombre in tema::nombres_de_esquemas() {
                            ui.selectable_value(
                                &mut self.borrador.esquema,
                                nombre.to_owned(),
                                nombre,
                            );
                        }
                    });
                ui.end_row();

                etiqueta(ui, "Tema");
                let elegible = self.borrador.esquema == "krust";
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(elegible, |ui| {
                        for (valor, nombre) in [
                            (Tema::Sistema, "Sistema"),
                            (Tema::Oscuro, "Oscuro"),
                            (Tema::Claro, "Claro"),
                        ] {
                            ui.selectable_value(&mut self.borrador.tema, valor, nombre);
                        }
                    });
                    if !elegible {
                        ui.weak("Lo fija el esquema elegido.");
                    }
                });
                ui.end_row();

                etiqueta(ui, "Color de acento");
                self.elegir_acento(ui);
                ui.end_row();

                etiqueta(ui, "Botones");
                ui.horizontal(|ui| {
                    for (valor, nombre) in [
                        (Botones::IconoYTexto, "Ícono y texto"),
                        (Botones::Icono, "Solo ícono"),
                        (Botones::Texto, "Solo texto"),
                    ] {
                        ui.selectable_value(&mut self.borrador.botones, valor, nombre);
                    }
                });
                ui.end_row();

                etiqueta(ui, "Tamaño de la interfaz");
                ui.horizontal(|ui| {
                    for (valor, nombre) in [
                        (TamanoInterfaz::Compacto, "Compacto"),
                        (TamanoInterfaz::Normal, "Normal"),
                        (TamanoInterfaz::Comodo, "Cómodo"),
                    ] {
                        ui.selectable_value(&mut self.borrador.tamano_interfaz, valor, nombre);
                    }
                });
                ui.end_row();

                etiqueta(ui, "Indicadores del Monitor");
                ui.horizontal(|ui| {
                    for (valor, nombre) in [
                        (Indicadores::Tacometro, "Tacómetro"),
                        (Indicadores::Luces, "Luces"),
                        (Indicadores::Numero, "Número"),
                    ] {
                        ui.selectable_value(&mut self.borrador.indicadores, valor, nombre);
                    }
                });
                ui.end_row();

                etiqueta(ui, "Ancho de pestañas");
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.borrador.ancho_pestanas,
                        AnchoPestanas::Dinamico,
                        "Según el título",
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
                            .clamping(egui::SliderClamping::Edits)
                            .suffix(" px"),
                    );
                });
                ui.end_row();

                let sin_color = tema::paleta_actual(ui.ctx()).borde;
                let colores = &mut self.borrador.colores_pestanas;
                for (etiqueta, campo) in [
                    ("Pestaña Ajustes", &mut colores.ajustes),
                    ("Pestaña Monitor", &mut colores.monitor),
                    ("Pestaña Avisos", &mut colores.avisos),
                    ("Pestaña SSH", &mut colores.ssh),
                ] {
                    super::buscar_ajuste::etiqueta(ui, etiqueta);
                    elegir_color(ui, campo, sin_color, "Sin color");
                    ui.end_row();
                }

                etiqueta(ui, "Barra superior");
                self.elegir_botones_de_barra(ui);
                ui.end_row();

                etiqueta(ui, "Vistas del panel lateral");
                self.elegir_vistas(ui);
                ui.end_row();

                ui.strong("Terminal");
                ui.end_row();

                etiqueta(ui, "Fuente");
                self.elegir_fuente(ui);
                ui.end_row();

                etiqueta(ui, "Añadir fuente");
                self.anadir_fuente(ui);
                ui.end_row();

                etiqueta(ui, "Tamaño de letra");
                ui.add(
                    egui::Slider::new(&mut self.borrador.tamano_fuente, 8.0..=48.0)
                        .step_by(1.0)
                        .clamping(egui::SliderClamping::Edits),
                );
                ui.end_row();

                etiqueta(ui, "Interlineado");
                ui.add(
                    egui::Slider::new(&mut self.borrador.interlineado, 1.0..=2.5)
                        .step_by(0.05)
                        .clamping(egui::SliderClamping::Edits),
                );
                ui.end_row();

                etiqueta(ui, "Margen");
                ui.add(
                    egui::Slider::new(&mut self.borrador.margen, 0.0..=64.0)
                        .step_by(2.0)
                        .clamping(egui::SliderClamping::Edits)
                        .suffix(" px"),
                );
                ui.end_row();

                etiqueta(ui, "Cursor");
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
            });
        ui.add_space(12.0);
        self.colores_propios(ui);
        self.restablecer(ui, |b, d| {
            b.esquema = d.esquema;
            b.tema = d.tema;
            b.colores = d.colores;
            b.colores_pestanas = d.colores_pestanas;
            b.botones = d.botones;
            b.tamano_interfaz = d.tamano_interfaz;
            b.indicadores = d.indicadores;
            b.fuente = d.fuente;
            b.tamano_fuente = d.tamano_fuente;
            b.interlineado = d.interlineado;
            b.margen = d.margen;
            b.cursor_forma = d.cursor_forma;
            b.cursor_parpadeo = d.cursor_parpadeo;
            b.ancho_pestanas = d.ancho_pestanas;
            b.ancho_pestana = d.ancho_pestana;
            b.barra = d.barra;
            b.vistas_laterales = d.vistas_laterales;
        });
    }

    fn elegir_botones_de_barra(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            let b = &mut self.borrador.barra;
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut b.buscar, "Buscar");
                ui.checkbox(&mut b.panel_lateral, "Panel lateral");
                ui.checkbox(&mut b.avisos, "Avisos");
                ui.checkbox(&mut b.monitor, "Monitor");
                ui.checkbox(&mut b.ajustes, "Ajustes");
            });
            ui.weak("Lo que ocultes se sigue abriendo con su atajo o con la paleta de comandos.");
        });
    }

    fn elegir_vistas(&mut self, ui: &mut egui::Ui) {
        let vistas = &mut self.borrador.vistas_laterales;
        let ocultas = VistaLateral::TODAS
            .into_iter()
            .filter(|v| !vistas.contains(v));
        // Las visibles, en su orden, y después las ocultas.
        let filas: Vec<(VistaLateral, Option<usize>)> = vistas
            .iter()
            .enumerate()
            .map(|(i, v)| (*v, Some(i)))
            .chain(ocultas.map(|v| (v, None)))
            .collect();
        let total = vistas.len();
        ui.vertical(|ui| {
            for (vista, lugar) in filas {
                ui.horizontal(|ui| {
                    let subir = Boton::nuevo(iconos::ARROW_UP, "Subir")
                        .angosto(true)
                        .puede(lugar.is_some_and(|i| i > 0));
                    if subir.mostrar(ui).clicked()
                        && let Some(i) = lugar
                    {
                        vistas.swap(i, i - 1);
                    }
                    let bajar = Boton::nuevo(iconos::ARROW_DOWN, "Bajar")
                        .angosto(true)
                        .puede(lugar.is_some_and(|i| i + 1 < total));
                    if bajar.mostrar(ui).clicked()
                        && let Some(i) = lugar
                    {
                        vistas.swap(i, i + 1);
                    }
                    let mut visible = lugar.is_some();
                    // Siempre queda una.
                    let puede = !visible || total > 1;
                    let casilla = egui::Checkbox::new(&mut visible, vista.nombre());
                    if ui.add_enabled(puede, casilla).changed() {
                        match lugar {
                            Some(i) => {
                                vistas.remove(i);
                            }
                            None => vistas.push(vista),
                        }
                    }
                });
            }
        });
    }

    /// Unas líneas de terminal con la fuente, los colores y el cursor elegidos.
    fn muestra(&self, ui: &mut egui::Ui) {
        let paleta = tema::paleta_actual(ui.ctx());
        let color = |n: u8| indexado(n, paleta);
        let b = &self.borrador;
        let fuente = egui::FontId::monospace(b.tamano_fuente);
        let alto = (b.tamano_fuente * b.interlineado).round();
        let lineas: [&[(&str, egui::Color32)]; 3] = [
            &[
                ("\u{f07b} ~/proyecto ", color(4)),
                ("\u{f418} main ", color(5)),
                ("$ ", color(2)),
                ("cargo test", paleta.texto),
            ],
            &[
                ("ok ", color(2)),
                ("12 pruebas  ", paleta.texto),
                ("aviso ", color(3)),
                ("error ", color(1)),
                ("0O 1lI áéñ →", color(6)),
            ],
            &[("$ ", color(2))],
        ];
        let ancho = ui.available_width().min(640.0);
        let tam = egui::vec2(ancho, alto * lineas.len() as f32 + 24.0);
        let (rect, _) = ui.allocate_exact_size(tam, egui::Sense::hover());
        let pintor = ui.painter_at(rect);
        pintor.rect(
            rect,
            6.0,
            paleta.fondo,
            egui::Stroke::new(1.0, paleta.borde),
            egui::StrokeKind::Inside,
        );
        let mut fin = rect.min;
        for (n, linea) in lineas.iter().enumerate() {
            fin = rect.min + egui::vec2(12.0, 12.0 + n as f32 * alto);
            for (texto, color) in *linea {
                let zona = pintor.text(fin, egui::Align2::LEFT_TOP, texto, fuente.clone(), *color);
                fin.x = zona.max.x;
            }
        }
        let celda = pintor
            .layout_no_wrap("M".to_owned(), fuente, paleta.texto)
            .size()
            .x;
        let cursor = match b.cursor_forma {
            FormaCursor::Bloque => egui::Rect::from_min_size(fin, egui::vec2(celda, alto)),
            FormaCursor::Barra => egui::Rect::from_min_size(fin, egui::vec2(2.0, alto)),
            FormaCursor::Subrayado => {
                egui::Rect::from_min_size(fin + egui::vec2(0.0, alto - 2.0), egui::vec2(celda, 2.0))
            }
        };
        pintor.rect_filled(cursor, 0.0, paleta.primario);
    }

    fn elegir_fuente(&mut self, ui: &mut egui::Ui) {
        const INCLUIDA: &str = "Incluida (JetBrains Mono)";
        let elegida = self.borrador.fuente.trim();
        let conocida = self.fuentes.iter().find(|f| f.ruta == elegida);
        let texto = if elegida.is_empty() {
            INCLUIDA.to_owned()
        } else if let Some(fuente) = conocida {
            fuente.nombre.clone()
        } else {
            Path::new(elegida)
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("fuente")
                .width(ANCHO)
                .selected_text(texto)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.borrador.fuente, String::new(), INCLUIDA);
                    for fuente in &self.fuentes {
                        ui.selectable_value(
                            &mut self.borrador.fuente,
                            fuente.ruta.clone(),
                            &fuente.nombre,
                        )
                        .on_hover_text(&fuente.ruta);
                    }
                });
            if self.buscando.is_some() {
                ui.spinner();
                ui.weak("Buscando fuentes…");
            }
        });
    }

    fn anadir_fuente(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            let mut elegida: Option<PathBuf> = ui.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .map(|archivo| archivo.path().to_path_buf())
                    .find(|ruta| !ruta.as_os_str().is_empty())
            });
            ui.horizontal(|ui| {
                let campo = ui.add(
                    tema::campo(&mut self.otra_fuente)
                        .hint_text("Arrastra aquí un .ttf u .otf, o escribe su ruta")
                        .desired_width(ANCHO),
                );
                let ruta = self.otra_fuente.trim().trim_matches('"');
                let intro = campo.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let boton = Boton::nuevo(iconos::PLUS, "Añadir")
                    .puede(!ruta.is_empty())
                    .mostrar(ui)
                    .clicked();
                if (boton || intro) && !ruta.is_empty() {
                    elegida = Some(ruta.into());
                }
            });
            if let Some(ruta) = elegida {
                match fuentes::agregar(&ruta) {
                    Ok(fuente) => {
                        self.borrador.fuente = fuente.ruta;
                        self.otra_fuente.clear();
                        self.error_de_fuente = None;
                        self.buscar_fuentes();
                    }
                    Err(error) => self.error_de_fuente = Some(error),
                }
            }
            if let Some(error) = &self.error_de_fuente {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.weak("Para prompts con iconos, usa una Nerd Font.");
        });
    }

    /// Botón que devuelve una sección a sus valores de fábrica. `copiar` pasa los de esa sección.
    fn restablecer(
        &mut self,
        ui: &mut egui::Ui,
        copiar: impl FnOnce(&mut Configuracion, Configuracion),
    ) {
        self.restablecer_con(ui, "Restablecer esta sección", copiar);
    }

    fn restablecer_con(
        &mut self,
        ui: &mut egui::Ui,
        nombre: &str,
        copiar: impl FnOnce(&mut Configuracion, Configuracion),
    ) {
        let mut de_fabrica = self.borrador.clone();
        copiar(&mut de_fabrica, Configuracion::default());
        ui.add_space(12.0);
        if Boton::nuevo(iconos::ARROW_COUNTER_CLOCKWISE, nombre)
            .puede(de_fabrica != self.borrador)
            .ayuda("Valores de fábrica. Se puede deshacer.")
            .mostrar(ui)
            .clicked()
        {
            self.borrador = de_fabrica;
            self.por_decir = Some("Opciones restablecidas.".to_owned());
        }
    }

    /// El del esquema, ocho a la vista y uno libre.
    fn elegir_acento(&mut self, ui: &mut egui::Ui) {
        let claro = self.esquema_claro(ui);
        let (.., del_esquema, _) = tema::colores_base(&self.borrador.esquema, claro);
        let guardado = self.borrador == self.guardada;
        let campo = &mut self.borrador.colores.primario;
        ui.vertical(|ui| {
            elegir_color(ui, campo, del_esquema, "El del esquema");
            let usado = tema::paleta_actual(ui.ctx()).primario;
            if guardado && tema::color_de_texto(campo).is_some_and(|c| c != usado) {
                ui.weak("En este tema se usa un tono parecido, para que se lea bien.");
            }
        });
    }

    fn esquema_claro(&self, ui: &egui::Ui) -> bool {
        match self.borrador.tema {
            Tema::Claro => true,
            Tema::Oscuro => false,
            Tema::Sistema => !ui.visuals().dark_mode,
        }
    }

    /// Cambios de color sueltos encima del esquema elegido: fondo, texto y los 16 ANSI.
    fn colores_propios(&mut self, ui: &mut egui::Ui) {
        const NOMBRES: [&str; 8] = [
            "negro", "rojo", "verde", "amarillo", "azul", "magenta", "cian", "blanco",
        ];
        let claro = self.esquema_claro(ui);
        let (fondo, texto, _, ansi) = super::tema::colores_base(&self.borrador.esquema, claro);
        let colores = &mut self.borrador.colores;
        let propios = egui::CollapsingHeader::new("Colores propios")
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
                if Boton::nuevo(iconos::ARROW_COUNTER_CLOCKWISE, "Quitar estos cambios")
                    .puede(!colores_vacios(colores))
                    .mostrar(ui)
                    .clicked()
                {
                    *colores = Colores {
                        primario: std::mem::take(&mut colores.primario),
                        ..Default::default()
                    };
                }
            });
        marcar(ui, "Colores propios", propios.header_response.rect);
    }

    fn terminal(&mut self, ui: &mut egui::Ui) {
        ui.heading("Terminal");
        ui.add_space(8.0);
        egui::Grid::new("terminal")
            .num_columns(2)
            .spacing([24.0, 12.0])
            .show(ui, |ui| {
                etiqueta(ui, "Pestañas nuevas");
                ui.checkbox(
                    &mut self.borrador.misma_carpeta,
                    "Empezar en la carpeta de la pestaña actual",
                )
                .on_hover_text("Sin marcar, empiezan en tu carpeta personal");
                ui.end_row();

                etiqueta(ui, "Integración con el shell");
                ui.checkbox(
                    &mut self.borrador.integracion_shell,
                    "Mostrar la carpeta actual y marcar cada comando (PowerShell y cmd)",
                );
                ui.end_row();

                etiqueta(ui, "Líneas de historial");
                ui.add(
                    egui::DragValue::new(&mut self.borrador.lineas_historial)
                        .range(0..=MAX_HISTORIAL)
                        .speed(100),
                );
                ui.end_row();

                etiqueta(ui, "Al cambiar el ancho");
                ui.checkbox(
                    &mut self.borrador.reflujo_lineas,
                    "Volver a repartir las líneas largas",
                );
                ui.end_row();

                etiqueta(ui, "Guardar la salida en");
                ui.vertical(|ui| {
                    let carpeta = &mut self.borrador.carpeta_salida;
                    let campo = tema::campo(carpeta)
                        .hint_text("Descargas")
                        .desired_width(ANCHO);
                    ui.add(campo).on_hover_text(
                        "Para «Guardar la salida en un archivo», en el menú de la pestaña",
                    );
                    let ruta = Path::new(carpeta.trim());
                    if !carpeta.trim().is_empty() && !enlaces::es_de_red(ruta) && !ruta.is_dir() {
                        advertencia(ui, "Esa carpeta no existe.");
                    }
                });
                ui.end_row();

                etiqueta(ui, "Resaltar");
                let r = &mut self.borrador.resaltado;
                ui.vertical(|ui| {
                    ui.checkbox(
                        &mut r.activo,
                        "Dar color a palabras cuando el programa no trae ninguno",
                    );
                    ui.add_enabled_ui(r.activo, |ui| {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut r.errores, "Errores")
                                .on_hover_text("error, failed, fatal, denied, fallo…");
                            ui.checkbox(&mut r.avisos, "Avisos")
                                .on_hover_text("warning, deprecated, timeout, advertencia…");
                            ui.checkbox(&mut r.direcciones, "Direcciones IP");
                        });
                    });
                });
                ui.end_row();

                etiqueta(ui, "Palabras propias");
                ui.add_enabled_ui(r.activo, |ui| {
                    ui.vertical(|ui| palabras_propias(ui, &mut r.palabras));
                });
                ui.end_row();
            });
        ui.add_space(12.0);
        ui.weak("La integración y el historial se aplican a las pestañas y paneles nuevos.");
        if self.falta_powershell {
            ui.add_space(16.0);
            ui.heading("Se recomienda PowerShell 7");
            ui.add_space(4.0);
            ui.label("No está instalado en este equipo. Ejecuta esta orden y reinicia Krust:");
            ui.add_space(4.0);
            orden_copiable(ui, INSTALAR_POWERSHELL);
        }
        self.restablecer(ui, |b, d| {
            b.misma_carpeta = d.misma_carpeta;
            b.integracion_shell = d.integracion_shell;
            b.lineas_historial = d.lineas_historial;
            b.reflujo_lineas = d.reflujo_lineas;
            b.carpeta_salida = d.carpeta_salida;
            b.resaltado = d.resaltado;
        });
    }

    /// Con `true`, el usuario pidió una notificación de prueba.
    fn comportamiento(&mut self, ui: &mut egui::Ui) -> bool {
        let mut probar = false;
        ui.heading("Comportamiento");
        ui.add_space(8.0);
        egui::Grid::new("comportamiento")
            .num_columns(2)
            .spacing([24.0, 12.0])
            .show(ui, |ui| {
                let b = &mut self.borrador;
                etiqueta(ui, "Al abrir Krust");
                ui.vertical(|ui| {
                    ui.checkbox(
                        &mut b.restaurar_sesion,
                        "Recuperar las pestañas y carpetas de la vez anterior",
                    );
                    ui.checkbox(&mut b.panel_lateral, "Mostrar el panel lateral");
                });
                ui.end_row();

                etiqueta(ui, "Abrir perfiles con");
                ui.horizontal(|ui| {
                    for (valor, nombre) in [
                        (AbrirPerfiles::UnClic, "Un clic"),
                        (AbrirPerfiles::DobleClic, "Doble clic"),
                    ] {
                        ui.selectable_value(&mut b.abrir_perfiles, valor, nombre)
                            .on_hover_text("En la lista del panel lateral");
                    }
                });
                ui.end_row();

                etiqueta(ui, "Al cerrar");
                ui.vertical(|ui| {
                    ui.checkbox(
                        &mut b.confirmar_cierre,
                        "Confirmar si hay algo en uso",
                    );
                    ui.add_enabled_ui(b.confirmar_cierre, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Sin preguntar por");
                            ui.add(
                                tema::campo(&mut b.cerrar_sin_preguntar)
                                    .hint_text("msedge, node")
                                    .desired_width(220.0),
                            )
                            .on_hover_text("Programas separados con comas");
                        });
                    });
                });
                ui.end_row();

                etiqueta(ui, "Portapapeles");
                ui.checkbox(
                    &mut b.permitir_osc52,
                    "Permitir que el programa del panel activo copie, también por SSH (OSC 52)",
                );
                ui.end_row();

                etiqueta(ui, "Avisos");
                ui.vertical(|ui| {
                    ui.checkbox(
                        &mut b.avisos,
                        "Notificar cuando un agente termina o pide permiso y Krust está detrás",
                    );
                    ui.horizontal(|ui| {
                        ui.label("Avisar de los comandos de más de");
                        ui.add(
                            egui::DragValue::new(&mut b.aviso_de_comando)
                                .range(0..=MAX_AVISO)
                                .suffix(" s"),
                        )
                        .on_hover_text(
                            "Quedan en la campana y, con la casilla de arriba, también se notifican. \
                             Con 0 no se avisa.",
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label("Quitar de la lista");
                        for (valor, nombre, ayuda) in [
                            (
                                QuitarAvisos::UnaHora,
                                "Una hora después de verlos",
                                "Los que no has visto no se quitan",
                            ),
                            (
                                QuitarAvisos::AlAbrirlos,
                                "Al abrirlos",
                                "También al ir a su terminal",
                            ),
                            (
                                QuitarAvisos::Nunca,
                                "Nunca",
                                "Quedan los últimos 50 hasta cerrar Krust",
                            ),
                        ] {
                            ui.selectable_value(&mut b.quitar_avisos, valor, nombre)
                                .on_hover_text(ayuda);
                        }
                    });
                    probar = Boton::nuevo(iconos::BELL, "Probar notificación")
                        .ayuda("Si no aparece, revisa el modo No interrumpir del sistema")
                        .mostrar(ui)
                        .clicked();
                });
                ui.end_row();

                etiqueta(ui, "Pegar comandos");
                ui.checkbox(&mut b.revisar_pegado, "Preguntar si parecen peligrosos");
                ui.end_row();

                etiqueta(ui, "Programas lanzados");
                ui.checkbox(&mut b.vigilar_procesos, "Avisar si parecen peligrosos");
                ui.end_row();

                etiqueta(ui, "Ctrl+clic en un archivo");
                ui.checkbox(
                    &mut b.visor,
                    "Ver el texto y las imágenes en Krust",
                );
                ui.end_row();

                etiqueta(ui, "Abrir archivos en");
                ui.horizontal(|ui| {
                    for (valor, nombre) in [
                        (AbrirArchivos::Panel, "Un panel junto a la terminal"),
                        (AbrirArchivos::Pestana, "Una pestaña"),
                    ] {
                        ui.selectable_value(&mut b.abrir_archivos, valor, nombre);
                    }
                });
                ui.end_row();

                etiqueta(ui, "Editor");
                ui.vertical(|ui| {
                    let editores = self
                        .editores
                        .get_or_insert_with(|| {
                            Consulta::nueva(ui.ctx(), || Some(enlaces::editores_instalados()))
                        })
                        .revisar()
                        .and_then(Option::as_deref)
                        .unwrap_or_default();
                    if !elegir_editor(ui, &mut b.editor, &mut self.otro_editor, editores) {
                        return;
                    }
                    ui.add(
                        tema::campo(&mut b.editor)
                            .hint_text("code.cmd -g {archivo}:{linea}:{columna}")
                            .desired_width(ANCHO),
                    );
                    let partes =
                        enlaces::argumentos_de_editor(&b.editor, Path::new("archivo"), None, None);
                    if !b.editor.trim().is_empty()
                        && partes.first().is_some_and(|p| !existe_programa(p))
                    {
                        advertencia(
                            ui,
                            "No se encuentra este programa. Si su ruta tiene espacios, ponla entre comillas.",
                        );
                    }
                });
                ui.end_row();
            });
        self.restablecer(ui, |b, d| {
            b.restaurar_sesion = d.restaurar_sesion;
            b.panel_lateral = d.panel_lateral;
            b.abrir_perfiles = d.abrir_perfiles;
            b.confirmar_cierre = d.confirmar_cierre;
            b.cerrar_sin_preguntar = d.cerrar_sin_preguntar;
            b.permitir_osc52 = d.permitir_osc52;
            b.avisos = d.avisos;
            b.aviso_de_comando = d.aviso_de_comando;
            b.quitar_avisos = d.quitar_avisos;
            b.visor = d.visor;
            b.abrir_archivos = d.abrir_archivos;
            b.revisar_pegado = d.revisar_pegado;
            b.vigilar_procesos = d.vigilar_procesos;
            b.editor = d.editor;
        });
        probar
    }

    fn perfiles(&mut self, ui: &mut egui::Ui) -> Option<super::servidores::Orden> {
        let total = self.borrador.perfiles.len();
        while self.claves.len() < total {
            self.claves.push(self.siguiente_clave);
            self.siguiente_clave += 1;
        }
        self.claves.truncate(total);

        ui.heading("Perfiles");
        ui.add_space(8.0);
        egui::Grid::new("perfiles")
            .num_columns(2)
            .spacing([24.0, 12.0])
            .show(ui, |ui| {
                etiqueta(ui, "Perfil predeterminado");
                egui::ComboBox::from_id_salt("perfil")
                    .width(ANCHO)
                    .selected_text(&self.predeterminado)
                    .show_ui(ui, |ui| {
                        for perfil in &self.disponibles {
                            ui.selectable_value(
                                &mut self.borrador.perfil_predeterminado,
                                perfil.nombre.clone(),
                                &perfil.nombre,
                            );
                        }
                    });
                ui.end_row();

                etiqueta(ui, "Shell personalizado");
                ui.vertical(|ui| {
                    ui.add(
                        tema::campo(&mut self.borrador.shell)
                            .hint_text("Vacío: ninguno")
                            .desired_width(ANCHO),
                    );
                    let shell = self.borrador.shell.trim();
                    if shell.is_empty() {
                        ui.weak(
                            "Un programa tuyo: sale primero en los perfiles, como «Personalizado».",
                        );
                    } else if !existe_programa(shell) {
                        advertencia(ui, "No se encuentra este programa.");
                    }
                });
                ui.end_row();

                etiqueta(ui, "Servidores SSH");
                ui.checkbox(
                    &mut self.borrador.ssh_desde_config,
                    "Ofrecer los de ~/.ssh/config como perfiles",
                );
                ui.end_row();
            });
        self.restablecer_con(ui, "Restablecer estas opciones", |b, d| {
            b.perfil_predeterminado = d.perfil_predeterminado;
            b.shell = d.shell;
            b.ssh_desde_config = d.ssh_desde_config;
        });
        ui.add_space(16.0);
        titulo(ui, "De este equipo");
        ui.add_space(4.0);
        ui.weak("Se detectan solos. Sin marcar, no salen en los menús.");
        ui.add_space(4.0);
        for detectado in self.del_equipo.clone() {
            self.perfil_del_equipo(ui, &detectado);
        }
        ui.add_space(16.0);
        let conexion = self.perfiles_propios(ui);
        ui.add_space(8.0);
        ui.weak("Los nueve primeros se abren con Ctrl+Mayús+1 a 9, si no cambiaste esos atajos.");
        ui.weak("Los servidores SSH se editan en el panel lateral, vista Perfiles.");
        self.por_ver = None;
        conexion
    }

    /// El perfil `i` lo agregó el usuario, y no es el cambio de uno del equipo.
    fn es_propio(&self, i: usize) -> bool {
        let perfil = &self.borrador.perfiles[i];
        self.propios.contains(&self.claves[i])
            || perfil.conexion != Conexion::Programa
            // Ese sigue a «Shell personalizado»: uno con su nombre es otro perfil.
            || perfil.nombre == PERSONALIZADO
            || !self.del_equipo.iter().any(|d| d.nombre == perfil.nombre)
    }

    fn perfil_del_equipo(&mut self, ui: &mut egui::Ui, detectado: &Perfil) {
        let nombre = &detectado.nombre;
        let cambiado =
            (0..self.claves.len()).find(|i| self.borrador.perfiles[*i].nombre == *nombre);
        if cambiado.is_some_and(|i| self.es_propio(i)) {
            ui.horizontal(|ui| {
                ui.add_space(ui.spacing().indent);
                ui.weak(format!("{nombre}  ·  lo reemplaza uno tuyo"));
            });
            return;
        }
        let mut perfil = cambiado
            .map_or(detectado, |i| &self.borrador.perfiles[i])
            .clone();
        let revision = cambiado
            .and_then(|i| self.revision.get(i).cloned())
            .unwrap_or_default();
        let ocultos = &mut self.borrador.perfiles_ocultos;
        let mut visible = !ocultos.contains(nombre);
        let mut titulo = nombre.clone();
        if *nombre == self.borrador.perfil_predeterminado {
            titulo += "  ·  predeterminado";
        }
        if cambiado.is_some() {
            titulo += "  ·  cambiado";
        }
        if revision.programa.is_some() || revision.carpeta.is_some() {
            titulo = format!("{}  {titulo}", egui_phosphor::regular::WARNING);
        }
        let clave = ui.scope_id().with(("perfil_del_equipo", nombre));
        let mut estado = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            clave,
            false,
        );
        if self.por_ver.as_deref() == Some(nombre) {
            estado.set_open(true);
            ui.scroll_to_cursor(Some(egui::Align::Min));
        }
        let mut desplegar = false;
        let mut cabecera = estado.show_header(ui, |ui| {
            if ui
                .checkbox(&mut visible, "")
                .on_hover_text("Mostrar en los menús")
                .changed()
            {
                if visible {
                    ocultos.retain(|o| o != nombre);
                } else {
                    ocultos.push(nombre.clone());
                }
            }
            let texto = egui::Label::new(titulo).selectable(false);
            desplegar = ui.add(texto.sense(egui::Sense::click())).clicked();
        });
        if desplegar {
            cabecera.toggle();
        }
        let mut restaurar = false;
        let mut duplicar = false;
        let puertos = &mut self.puertos;
        cabecera.body(|ui| {
            if nombre == PERSONALIZADO {
                ui.weak("Se cambia arriba, en «Shell personalizado».");
            } else {
                egui::Grid::new(clave.with("campos"))
                    .num_columns(2)
                    .spacing([16.0, 8.0])
                    .show(ui, |ui| {
                        campos_de(ui, clave, &mut perfil, &revision, puertos)
                    });
            }
            ui.horizontal(|ui| {
                restaurar = Boton::nuevo(iconos::ARROW_COUNTER_CLOCKWISE, "Restaurar")
                    .puede(cambiado.is_some())
                    .ayuda("Como se detectó")
                    .mostrar(ui)
                    .clicked();
                duplicar = Boton::nuevo(iconos::COPY, "Duplicar")
                    .ayuda("Un perfil tuyo a partir de este")
                    .mostrar(ui)
                    .clicked();
            });
        });
        if duplicar {
            self.agregar_perfil(perfil);
        } else if restaurar && let Some(i) = cambiado {
            self.borrador.perfiles.remove(i);
            self.claves.remove(i);
            self.por_decir = Some(format!("«{nombre}» restaurado."));
        } else if let Some(i) = cambiado {
            self.borrador.perfiles[i] = perfil;
        } else if perfil != *detectado {
            let base = &self.del_equipo;
            let lugar = self.borrador.cambiar_perfil_del_equipo(base, perfil);
            self.claves.insert(lugar, self.siguiente_clave);
            self.siguiente_clave += 1;
        }
    }

    /// Agrega un perfil propio, abierto y con un nombre libre.
    fn agregar_perfil(&mut self, mut perfil: Perfil) {
        let base = match perfil.nombre.as_str() {
            "" => "Nueva terminal".to_owned(),
            nombre => format!("{nombre} (copia)"),
        };
        let libre = |n: &String| !self.disponibles.iter().any(|p| p.nombre == *n);
        perfil.nombre = std::iter::once(base.clone())
            .chain((2..).map(|n| format!("{base} {n}")))
            .find(libre)
            .unwrap_or(base);
        self.borrador.perfiles.push(perfil);
        self.recien_creado = Some(self.siguiente_clave);
        self.claves.push(self.siguiente_clave);
        self.siguiente_clave += 1;
        self.recalcular();
    }

    fn perfiles_propios(&mut self, ui: &mut egui::Ui) -> Option<super::servidores::Orden> {
        titulo(ui, "Tuyos");
        ui.add_space(4.0);
        let indices: Vec<usize> = (0..self.claves.len())
            .filter(|i| self.es_propio(*i))
            .collect();
        if indices.is_empty() {
            ui.weak("Un programa, un servidor telnet o un puerto serie.");
        }
        let mut quitar = None;
        let mut duplicar = None;
        let mut mover: Option<(usize, usize)> = None;
        let mut renombrado = None;
        for (n, &i) in indices.iter().enumerate() {
            let perfil = &mut self.borrador.perfiles[i];
            let clave = self.claves[i];
            self.propios.insert(clave);
            let mut revision = self.revision.get(i).cloned().unwrap_or_default();
            if self.del_equipo.iter().any(|d| d.nombre == perfil.nombre) {
                let oculto = self.borrador.perfiles_ocultos.contains(&perfil.nombre)
                    && perfil.conexion == Conexion::Programa;
                let texto = if oculto {
                    "Es el nombre de uno oculto de este equipo: tampoco saldría en los menús."
                } else {
                    "Es el nombre de uno de este equipo: lo reemplazaría."
                };
                revision.nombre.get_or_insert(texto);
            }
            let mut titulo = if perfil.nombre.trim().is_empty() {
                "(sin nombre)".to_owned()
            } else {
                perfil.nombre.clone()
            };
            if perfil.nombre == self.borrador.perfil_predeterminado {
                titulo += "  ·  predeterminado";
            }
            if revision.nombre.is_some()
                || revision.programa.is_some()
                || revision.carpeta.is_some()
            {
                titulo = format!("{}  {titulo}", egui_phosphor::regular::WARNING);
            }
            let id = egui::Id::unique(("perfil_ajustes", clave));
            let por_ver = self.por_ver.as_ref() == Some(&perfil.nombre);
            if por_ver {
                ui.scroll_to_cursor(Some(egui::Align::Min));
            }
            egui::CollapsingHeader::new(titulo)
                .id_salt(id)
                .open(por_ver.then_some(true))
                .default_open(self.recien_creado == Some(clave))
                .show(ui, |ui| {
                    egui::Grid::new(id.with("campos"))
                        .num_columns(2)
                        .spacing([16.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("Nombre");
                            ui.vertical(|ui| {
                                let anterior = perfil.nombre.clone();
                                let campo = tema::campo(&mut perfil.nombre).desired_width(ANCHO);
                                if ui.add(campo).changed() {
                                    renombrado = Some((anterior, perfil.nombre.clone()));
                                }
                                if let Some(texto) = revision.nombre {
                                    advertencia(ui, texto);
                                }
                            });
                            ui.end_row();

                            if perfil.conexion != Conexion::Programa {
                                ui.label("Tipo");
                                elegir_conexion(ui, clave, perfil);
                                ui.end_row();
                            }

                            campos_de(ui, id, perfil, &revision, &mut self.puertos);
                        });
                    ui.horizontal(|ui| {
                        let anterior = n.checked_sub(1).map(|n| indices[n]);
                        let siguiente = indices.get(n + 1).copied();
                        for (icono, texto, otro) in [
                            (iconos::ARROW_UP, "Subir", anterior),
                            (iconos::ARROW_DOWN, "Bajar", siguiente),
                        ] {
                            let boton = Boton::nuevo(icono, texto).puede(otro.is_some());
                            if boton.mostrar(ui).clicked() {
                                mover = otro.map(|otro| (i, otro));
                            }
                        }
                        if Boton::nuevo(iconos::COPY, "Duplicar").mostrar(ui).clicked() {
                            duplicar = Some(perfil.clone());
                        }
                        if Boton::nuevo(iconos::TRASH, "Quitar").mostrar(ui).clicked() {
                            quitar = Some(i);
                        }
                    });
                });
        }
        // El predeterminado se guarda por nombre: si se renombra ese perfil, lo sigue.
        if let Some((anterior, nuevo)) = renombrado
            && self.borrador.perfil_predeterminado == anterior
        {
            self.borrador.perfil_predeterminado = nuevo;
        }
        if let Some((desde, hasta)) = mover {
            self.borrador.perfiles.swap(desde, hasta);
            self.claves.swap(desde, hasta);
        }
        if let Some(i) = quitar {
            let quitado = self.borrador.perfiles.remove(i);
            self.claves.remove(i);
            let abiertas = match super::panel::sesiones_de(&quitado) {
                0 => String::new(),
                n => format!(" {}", super::siguen_abiertas(n)),
            };
            self.por_decir = Some(format!("Perfil «{}» quitado.{abiertas}", quitado.nombre));
        }
        ui.add_space(8.0);
        let mut conexion = None;
        ui.horizontal(|ui| {
            let terminal = Boton::nuevo(iconos::TERMINAL_WINDOW, "Añadir terminal")
                .ayuda("Un programa que se abre en una pestaña")
                .mostrar(ui);
            if terminal.clicked() {
                duplicar = Some(Perfil::default());
            }
            conexion = super::lateral::menu_agregar_conexion(ui);
        });
        if let Some(perfil) = duplicar {
            self.agregar_perfil(perfil);
        }
        conexion
    }

    fn atajos(&mut self, ui: &mut egui::Ui) {
        titulo(ui, "Atajos de teclado");
        ui.add_space(4.0);
        ui.weak("Haz clic en un atajo y pulsa la combinación nueva. Escape cancela.");
        ui.add_space(8.0);
        let acciones = atajos::acciones();
        self.grabar(ui.ctx());
        let combinaciones: Vec<_> = acciones
            .iter()
            .map(|a| atajos::parsear(atajos::vigente(&self.borrador.atajos, a)).ok())
            .collect();
        egui::Grid::new("lista_atajos")
            .num_columns(4)
            .spacing([24.0, 6.0])
            .striped(true)
            .show(ui, |ui| {
                for (i, accion) in acciones.iter().enumerate() {
                    ui.label(&accion.etiqueta);
                    let grabando = self.grabando == Some(accion.nombre);
                    let texto = atajos::vigente(&self.borrador.atajos, accion).to_owned();
                    let visible = if grabando {
                        "Pulsa las teclas…".to_owned()
                    } else if texto.is_empty() {
                        "Sin atajo".to_owned()
                    } else {
                        atajos::mostrar_atajo(&texto)
                    };
                    let boton = egui::Button::new(visible)
                        .selected(grabando)
                        .min_size(egui::vec2(200.0, 0.0));
                    let respuesta = ui.add(boton);
                    if respuesta.clicked() {
                        self.grabando = (!grabando).then_some(accion.nombre);
                        self.error_de_atajo = None;
                        // Sin foco: si no, Espacio o Intro volverían a pulsar el botón.
                        respuesta.surrender_focus();
                    } else if grabando && respuesta.clicked_elsewhere() {
                        self.grabando = None;
                    }
                    ui.horizontal(|ui| {
                        if Boton::nuevo(iconos::X, "Dejar sin atajo")
                            .angosto(true)
                            .puede(!texto.is_empty())
                            .mostrar(ui)
                            .clicked()
                        {
                            self.borrador
                                .atajos
                                .insert(accion.nombre.to_owned(), String::new());
                        }
                        let propio = self.borrador.atajos.contains_key(accion.nombre);
                        let volver =
                            format!("Volver a {}", atajos::mostrar_atajo(accion.de_fabrica));
                        if Boton::nuevo(iconos::ARROW_COUNTER_CLOCKWISE, &volver)
                            .angosto(true)
                            .puede(propio)
                            .mostrar(ui)
                            .clicked()
                        {
                            self.borrador.atajos.remove(accion.nombre);
                        }
                    });
                    let repetido = combinaciones[i].and_then(|c| {
                        (0..acciones.len()).find(|&j| j != i && combinaciones[j] == Some(c))
                    });
                    if grabando && let Some(error) = &self.error_de_atajo {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    } else if let Some(j) = repetido {
                        advertencia(ui, &format!("También es «{}»", acciones[j].etiqueta));
                    } else {
                        ui.label("");
                    }
                    ui.end_row();
                }
            });
        ui.add_space(8.0);
        if Boton::nuevo(iconos::ARROW_COUNTER_CLOCKWISE, "Restablecer todos")
            .puede(!self.borrador.atajos.is_empty())
            .ayuda("Atajos de fábrica. Se puede deshacer.")
            .mostrar(ui)
            .clicked()
        {
            self.borrador.atajos.clear();
        }
    }

    /// Toma las teclas pulsadas mientras se graba un atajo.
    fn grabar(&mut self, ctx: &egui::Context) {
        let Some(nombre) = self.grabando else {
            return;
        };
        let eventos = ctx.input_mut(|i| {
            let (teclas, resto) = std::mem::take(&mut i.events).into_iter().partition(|e| {
                matches!(
                    e,
                    egui::Event::Key { .. }
                        | egui::Event::Text(_)
                        | egui::Event::Copy
                        | egui::Event::Cut
                        | egui::Event::Paste(_)
                )
            });
            i.events = resto;
            let teclas: Vec<egui::Event> = teclas;
            teclas
        });
        for evento in eventos {
            let (tecla, fisica, m) = match evento {
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    modifiers,
                    ..
                } => (key, physical_key, modifiers),
                egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_) => {
                    self.error_de_atajo = Some("Reservada para copiar, cortar y pegar.".to_owned());
                    continue;
                }
                _ => continue,
            };
            if tecla == egui::Key::Escape && !m.any() {
                self.grabando = None;
                return;
            }
            // Con Mayús, los números escriben otro símbolo: vale la tecla.
            let tecla = fisica
                .filter(|f| f.name().parse::<u8>().is_ok())
                .unwrap_or(tecla);
            let texto = atajos::escribir(m, tecla);
            match atajos::parsear(&texto) {
                Ok(combinacion) => {
                    let de_fabrica = atajos::acciones()
                        .iter()
                        .find(|a| a.nombre == nombre)
                        .is_some_and(|a| atajos::parsear(a.de_fabrica) == Ok(combinacion));
                    if de_fabrica {
                        self.borrador.atajos.remove(nombre);
                    } else {
                        self.borrador.atajos.insert(nombre.to_owned(), texto);
                    }
                    self.grabando = None;
                    self.error_de_atajo = None;
                    return;
                }
                Err(_) if !m.ctrl && !m.alt => {
                    self.error_de_atajo = Some("Debe llevar Ctrl o Alt.".to_owned());
                }
                Err(_) => self.error_de_atajo = Some("Esa tecla no se puede usar.".to_owned()),
            }
        }
    }

    fn avanzado(&mut self, ui: &mut egui::Ui) -> Option<Resultado> {
        let mut resultado = None;
        ui.heading("Avanzado");
        ui.add_space(8.0);
        etiqueta(ui, "Archivo de configuración");
        if let Some(ruta) = Configuracion::ruta() {
            ui.weak(ruta.display().to_string());
        }
        ui.horizontal(|ui| {
            if Boton::nuevo(iconos::ARROW_SQUARE_OUT, "Abrir config.toml")
                .mostrar(ui)
                .clicked()
                && let Err(error) = Configuracion::abrir_en_editor()
            {
                self.mensaje = Some(error);
            }
            if Boton::nuevo(iconos::ARROW_CLOCKWISE, "Recargar ahora")
                .mostrar(ui)
                .clicked()
            {
                resultado = Some(Resultado::Recargar);
            }
        });
        ui.weak("Con esta pestaña abierta, lo que guardes en el archivo se aplica solo.");
        ui.add_space(16.0);
        titulo(ui, "Actualizaciones");
        ui.add_space(4.0);
        ui.checkbox(
            &mut self.borrador.buscar_actualizaciones,
            "Buscar versiones nuevas en GitHub una vez al día",
        );
        ui.horizontal(|ui| {
            let estado = actualizaciones::estado();
            let libre = !matches!(estado, Estado::Buscando | Estado::Descargando(_));
            if Boton::nuevo(iconos::MAGNIFYING_GLASS, "Buscar ahora")
                .puede(libre)
                .mostrar(ui)
                .clicked()
            {
                actualizaciones::buscar_ahora(ui.ctx());
            }
            let mut nueva = None;
            ui.label(match estado {
                Estado::SinBuscar => format!("Tienes la {}.", Version::actual()),
                Estado::Buscando => "Buscando…".to_owned(),
                Estado::AlDia => format!("Tienes la {}, la más reciente.", Version::actual()),
                Estado::Fallo(error) => error,
                Estado::Descargando(version) => format!("Descargando la {version}…"),
                Estado::Disponible(version, _) | Estado::Lista(version, ..) => {
                    nueva = Some(version);
                    format!("Tienes la {}.", Version::actual())
                }
            });
            if let Some(version) = nueva {
                let texto = format!("Actualizar a la {version}");
                if super::dialogo::boton_principal(ui, &texto, false, true).clicked() {
                    resultado = Some(Resultado::Actualizar);
                }
            }
        });
        self.restablecer(ui, |b, d| {
            b.buscar_actualizaciones = d.buscar_actualizaciones
        });
        resultado
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_guia_de_starship_sigue_al_sistema_y_al_shell() {
        let activar = |sistema, shell| guia_de_starship(sistema, shell)[1].1.clone();
        assert!(activar("windows", "").contains("$PROFILE"));
        let zsh = "echo 'eval \"$(starship init zsh)\"' >> ~/.zshrc";
        assert_eq!(activar("macos", ""), zsh);
        assert_eq!(activar("linux", "/usr/bin/zsh"), zsh);
        assert!(activar("linux", "/bin/bash").ends_with("~/.bashrc"));
        assert!(activar("macos", "/bin/bash").ends_with("~/.bash_profile"));
        assert_eq!(
            activar("linux", "/usr/bin/fish"),
            "echo 'starship init fish | source' >> ~/.config/fish/config.fish"
        );
    }

    #[test]
    fn deshacer_dos_veces_seguidas_retrocede_dos_cambios() {
        let con_margen = |margen| Configuracion {
            margen,
            ..Configuracion::default()
        };
        let mut ajustes = Ajustes::default();
        ajustes.tomar(&con_margen(3.0));
        ajustes.historial = vec![con_margen(1.0), con_margen(2.0)];
        // El segundo clic llega antes de que se guarde el primero.
        for esperado in [2.0, 1.0] {
            let sin_guardar = ajustes.borrador != ajustes.guardada;
            ajustes.deshacer(sin_guardar);
            assert_eq!(ajustes.borrador.margen, esperado);
        }
    }

    #[test]
    fn un_perfil_propio_con_el_nombre_de_uno_del_equipo_no_se_confunde_con_el() {
        let ctx = egui::Context::default();
        let mut configuracion = Configuracion::default();
        let detectado = configuracion.perfiles_del_equipo()[0].clone();
        configuracion.perfiles.push(Perfil {
            conexion: Conexion::Telnet,
            destino: "10.0.0.1".to_owned(),
            ..detectado.clone()
        });
        let mut ajustes = Ajustes::default();
        ajustes.tomar(&configuracion);
        ajustes.seccion = Seccion::Perfiles;
        for _ in 0..3 {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                ajustes.perfiles(ui);
            })
            .textures_delta
            .clear();
        }
        assert_eq!(ajustes.borrador.perfiles, configuracion.perfiles);
        // Desde el panel lateral se quitan perfiles: las claves no deben quedar de más.
        ajustes.tomar(&Configuracion::default());
        ctx.run_ui(egui::RawInput::default(), |ui| {
            ajustes.perfiles(ui);
        })
        .textures_delta
        .clear();
        assert!(ajustes.claves.is_empty() && ajustes.propios.is_empty());
    }

    #[test]
    fn grabar_un_atajo_usa_la_tecla_fisica_y_exige_un_modificador() {
        let ctx = egui::Context::default();
        let mut ajustes = Ajustes::default();
        let mut pulsar = |tecla, fisica, modifiers| {
            ajustes.grabando = Some("nueva_pestana");
            let entrada = egui::RawInput {
                events: vec![egui::Event::Key {
                    key: tecla,
                    physical_key: Some(fisica),
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            ctx.run_ui(entrada, |ui| ajustes.grabar(ui.ctx()))
                .textures_delta
                .clear();
            (
                ajustes.grabando.is_some(),
                ajustes.borrador.atajos.get("nueva_pestana").cloned(),
            )
        };
        use egui::{Key, Modifiers};
        let ctrl_mayus = Modifiers::CTRL | Modifiers::SHIFT;
        assert_eq!(
            pulsar(Key::Exclamationmark, Key::Num1, ctrl_mayus),
            (false, Some("ctrl+shift+1".to_owned()))
        );
        // El de fábrica no se escribe como personalizado.
        assert_eq!(pulsar(Key::Enter, Key::Enter, ctrl_mayus), (false, None));
        assert_eq!(pulsar(Key::A, Key::A, Modifiers::NONE), (true, None));
        assert_eq!(
            pulsar(Key::Escape, Key::Escape, Modifiers::NONE),
            (false, None)
        );
    }
}
