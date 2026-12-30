//! Índice de las opciones de Ajustes, para encontrarlas desde la paleta de comandos y desde el
//! filtro de Ajustes, y para llevar a la elegida.

use eframe::egui;

use super::comandos::coincide;
use super::tema;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Seccion {
    #[default]
    Apariencia,
    Terminal,
    Prompt,
    Comportamiento,
    Perfiles,
    Atajos,
    Avanzado,
}

impl Seccion {
    pub const TODAS: [(Seccion, &'static str); 7] = [
        (Seccion::Apariencia, "Apariencia"),
        (Seccion::Terminal, "Terminal"),
        (Seccion::Prompt, "Prompt"),
        (Seccion::Comportamiento, "Comportamiento"),
        (Seccion::Perfiles, "Perfiles"),
        (Seccion::Atajos, "Atajos"),
        (Seccion::Avanzado, "Avanzado"),
    ];

    pub fn nombre(self) -> &'static str {
        Self::TODAS
            .iter()
            .find(|(s, _)| *s == self)
            .map_or("", |(_, nombre)| nombre)
    }
}

pub struct Opcion {
    pub seccion: Seccion,
    /// El texto que tiene en Ajustes.
    pub nombre: &'static str,
    /// Otras palabras con las que se la puede buscar.
    pub claves: &'static str,
}

const fn o(seccion: Seccion, nombre: &'static str, claves: &'static str) -> Opcion {
    Opcion {
        seccion,
        nombre,
        claves,
    }
}

use Seccion::{Apariencia, Atajos, Avanzado, Comportamiento, Perfiles, Prompt, Terminal};

pub const OPCIONES: &[Opcion] = &[
    o(
        Apariencia,
        "Esquema de colores",
        "dracula nord gruvbox solarized",
    ),
    o(Apariencia, "Tema", "oscuro claro sistema noche"),
    o(Apariencia, "Color de acento", "primario"),
    o(Apariencia, "Botones", "ícono texto"),
    o(
        Apariencia,
        "Tamaño de la interfaz",
        "compacto normal cómodo grande escala",
    ),
    o(
        Apariencia,
        "Indicadores del Monitor",
        "tacómetro luces número",
    ),
    o(Apariencia, "Ancho de pestañas", "fijo título"),
    o(Apariencia, "Pestaña Ajustes", "color"),
    o(Apariencia, "Pestaña Monitor", "color"),
    o(Apariencia, "Pestaña Avisos", "color"),
    o(Apariencia, "Pestaña SSH", "color"),
    o(
        Apariencia,
        "Barra superior",
        "botones ocultar mostrar lupa campana",
    ),
    o(
        Apariencia,
        "Vistas del panel lateral",
        "orden ocultar mostrar sesiones agentes archivos git perfiles",
    ),
    o(Apariencia, "Fuente", "letra tipografía"),
    o(Apariencia, "Añadir fuente", "letra tipografía ttf otf"),
    o(Apariencia, "Tamaño de letra", "fuente zoom"),
    o(Apariencia, "Interlineado", "alto de línea espacio"),
    o(Apariencia, "Margen", "borde espacio"),
    o(Apariencia, "Cursor", "bloque barra subrayado parpadeo"),
    o(Apariencia, "Colores propios", "fondo texto ansi 16"),
    o(Terminal, "Pestañas nuevas", "misma carpeta"),
    o(
        Terminal,
        "Integración con el shell",
        "carpeta powershell cmd",
    ),
    o(Terminal, "Líneas de historial", "desplazamiento scroll"),
    o(
        Terminal,
        "Al cambiar el ancho",
        "repartir líneas largas reflujo",
    ),
    o(
        Terminal,
        "Guardar la salida en",
        "carpeta archivo registro log grabar",
    ),
    o(
        Terminal,
        "Resaltar",
        "palabras color error warning aviso ip direcciones",
    ),
    o(Terminal, "Palabras propias", "resaltar color"),
    o(
        Prompt,
        "Prompt",
        "starship git hora usuario íconos lenguajes",
    ),
    o(
        Comportamiento,
        "Al abrir Krust",
        "recuperar restaurar sesión panel lateral inicio",
    ),
    o(Comportamiento, "Abrir perfiles con", "clic doble"),
    o(Comportamiento, "Al cerrar", "confirmar preguntar salir"),
    o(Comportamiento, "Portapapeles", "copiar osc 52"),
    o(
        Comportamiento,
        "Avisos",
        "notificar notificaciones campana agente quitar borrar lista",
    ),
    o(Comportamiento, "Pegar comandos", "peligrosos seguridad"),
    o(
        Comportamiento,
        "Programas lanzados",
        "peligrosos vigilar procesos seguridad",
    ),
    o(Comportamiento, "Abrir archivos en", "visor panel pestaña"),
    o(
        Comportamiento,
        "Ctrl+clic en un archivo",
        "visor imágenes abrir",
    ),
    o(Comportamiento, "Editor", "código vscode programa abrir"),
    o(Perfiles, "Perfil predeterminado", "shell terminal"),
    o(Perfiles, "Shell personalizado", "programa"),
    o(Perfiles, "Servidores SSH", "config"),
    o(
        Perfiles,
        "De este equipo",
        "ocultar perfiles wsl git bash powershell cmd",
    ),
    o(Perfiles, "Tuyos", "añadir terminal telnet serie com"),
    o(Atajos, "Atajos de teclado", "teclas combinación"),
    o(Avanzado, "Archivo de configuración", "config.toml recargar"),
    o(Avanzado, "Actualizaciones", "versión nueva github"),
];

/// Opciones que coinciden con todas las palabras.
pub fn buscar(filtro: &str) -> impl Iterator<Item = &'static Opcion> {
    OPCIONES.iter().filter(move |opcion| {
        let texto = format!(
            "{} {} {}",
            opcion.nombre,
            opcion.claves,
            opcion.seccion.nombre()
        );
        coincide(&texto, filtro)
    })
}

fn clave() -> egui::Id {
    egui::Id::unique("ajuste_buscado")
}

/// La opción que hay que mostrar y hasta cuándo se resalta. Sin hora, todavía no se llegó a ella.
#[derive(Clone, Copy)]
struct Buscado {
    nombre: &'static str,
    hasta: Option<f64>,
}

/// La próxima vez que se dibuje esa opción, se desplaza hasta ella y se resalta.
pub fn llevar_a(ctx: &egui::Context, nombre: &'static str) {
    let buscado = Buscado {
        nombre,
        hasta: None,
    };
    ctx.data_mut(|d| d.insert_temp(clave(), buscado));
    ctx.request_repaint();
}

/// Si es la opción que se buscó, va a ella y la marca unos segundos.
pub fn marcar(ui: &egui::Ui, nombre: &str, rect: egui::Rect) {
    const SEGUNDOS: f64 = 2.5;
    let ctx = ui.ctx();
    let Some(buscado) = ctx.data(|d| d.get_temp::<Buscado>(clave())) else {
        return;
    };
    if buscado.nombre != nombre {
        return;
    }
    let ahora = ctx.input(|i| i.time);
    let hasta = buscado.hasta.unwrap_or(ahora + SEGUNDOS);
    if buscado.hasta.is_none() {
        ui.scroll_to_rect(rect, Some(egui::Align::Center));
        let buscado = Buscado {
            hasta: Some(hasta),
            ..buscado
        };
        ctx.data_mut(|d| d.insert_temp(clave(), buscado));
    }
    if ahora < hasta {
        let paleta = tema::paleta_actual(ctx);
        let trazo = egui::Stroke::new(2.0, paleta.primario);
        ui.painter()
            .rect_stroke(rect.expand(4.0), 4.0, trazo, egui::StrokeKind::Outside);
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(hasta - ahora));
    } else {
        ctx.data_mut(|d| d.remove::<Buscado>(clave()));
    }
}

/// Nombre de una opción en Ajustes.
pub fn etiqueta(ui: &mut egui::Ui, nombre: &str) {
    let resp = super::tema::etiqueta_de_fila(ui, nombre);
    marcar(ui, nombre, resp.rect);
}

/// Título de un grupo de Ajustes que se puede buscar.
pub fn titulo(ui: &mut egui::Ui, nombre: &str) {
    let resp = ui.heading(nombre);
    marcar(ui, nombre, resp.rect);
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_busca_por_nombre_por_otras_palabras_y_por_seccion() {
        let nombres = |filtro| buscar(filtro).map(|o| o.nombre).collect::<Vec<_>>();
        assert_eq!(nombres("margen"), ["Margen"]);
        assert_eq!(nombres("PARPADEO"), ["Cursor"]);
        assert_eq!(nombres("comportamiento editor"), ["Editor"]);
        assert!(nombres("zzz").is_empty());
    }

    /// Una opción que cambie de nombre en la pantalla dejaría de encontrarse.
    #[test]
    fn el_indice_y_la_pantalla_dicen_lo_mismo() {
        let ajustes = include_str!("ajustes.rs");
        let ajustes = ajustes.split("mod pruebas").next().unwrap();
        let fuente = format!("{ajustes}{}", include_str!("ajustes/prompt.rs"));
        for opcion in OPCIONES {
            let nombre = format!("\"{}\"", opcion.nombre);
            assert!(fuente.contains(&nombre), "falta en Ajustes: {nombre}");
        }
        for funcion in ["etiqueta(ui, \"", "titulo(ui, \""] {
            for resto in fuente.split(funcion).skip(1) {
                let nombre = resto.split('"').next().unwrap();
                assert!(
                    OPCIONES.iter().any(|o| o.nombre == nombre),
                    "falta en el índice: {nombre}"
                );
            }
        }
    }
}
