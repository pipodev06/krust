//! Atajos de teclado de la aplicación: valores por defecto y los que el usuario cambia
//! en la sección `[atajos]` de `config.toml`.

use std::collections::BTreeMap;

use eframe::egui::{self, Key, Modifiers};

use super::disposicion::{Direccion, Eje};

/// Lo que puede pedir un atajo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Orden {
    NuevaPestana,
    Dividir(Eje),
    CerrarPanel,
    PestanaSiguiente,
    PestanaAnterior,
    /// Mueve la pestaña activa un lugar: -1 a la izquierda, 1 a la derecha.
    MoverPestana(i8),
    Foco(Direccion),
    Ajustes,
    /// Abre la búsqueda en el panel con el foco.
    Buscar,
    /// Cambia el tamaño de la fuente: +1, -1 o 0 para volver al tamaño por defecto.
    Zoom(i8),
    /// Nueva pestaña con el perfil número `n` (empezando en 0).
    PestanaConPerfil(usize),
}

struct Definicion {
    nombre: &'static str,
    atajo: &'static str,
    orden: Orden,
}

const fn d(nombre: &'static str, atajo: &'static str, orden: Orden) -> Definicion {
    Definicion {
        nombre,
        atajo,
        orden,
    }
}

const DEFINICIONES: &[Definicion] = &[
    d("nueva_pestana", "ctrl+shift+t", Orden::NuevaPestana),
    d(
        "dividir_derecha",
        "ctrl+shift+d",
        Orden::Dividir(Eje::Horizontal),
    ),
    d(
        "dividir_abajo",
        "ctrl+shift+e",
        Orden::Dividir(Eje::Vertical),
    ),
    d("cerrar_panel", "ctrl+shift+w", Orden::CerrarPanel),
    d("pestana_siguiente", "ctrl+tab", Orden::PestanaSiguiente),
    d("pestana_anterior", "ctrl+shift+tab", Orden::PestanaAnterior),
    d(
        "mover_pestana_izquierda",
        "ctrl+shift+pageup",
        Orden::MoverPestana(-1),
    ),
    d(
        "mover_pestana_derecha",
        "ctrl+shift+pagedown",
        Orden::MoverPestana(1),
    ),
    d(
        "foco_izquierda",
        "alt+shift+izquierda",
        Orden::Foco(Direccion::Izquierda),
    ),
    d(
        "foco_derecha",
        "alt+shift+derecha",
        Orden::Foco(Direccion::Derecha),
    ),
    d(
        "foco_arriba",
        "alt+shift+arriba",
        Orden::Foco(Direccion::Arriba),
    ),
    d(
        "foco_abajo",
        "alt+shift+abajo",
        Orden::Foco(Direccion::Abajo),
    ),
    d("ajustes", "ctrl+coma", Orden::Ajustes),
    d("buscar", "ctrl+shift+f", Orden::Buscar),
    d("zoom_mas", "ctrl+mas", Orden::Zoom(1)),
    d("zoom_mas_alterno", "ctrl+igual", Orden::Zoom(1)),
    d("zoom_menos", "ctrl+menos", Orden::Zoom(-1)),
    d("zoom_reiniciar", "ctrl+0", Orden::Zoom(0)),
    d("perfil_1", "ctrl+shift+1", Orden::PestanaConPerfil(0)),
    d("perfil_2", "ctrl+shift+2", Orden::PestanaConPerfil(1)),
    d("perfil_3", "ctrl+shift+3", Orden::PestanaConPerfil(2)),
    d("perfil_4", "ctrl+shift+4", Orden::PestanaConPerfil(3)),
    d("perfil_5", "ctrl+shift+5", Orden::PestanaConPerfil(4)),
    d("perfil_6", "ctrl+shift+6", Orden::PestanaConPerfil(5)),
    d("perfil_7", "ctrl+shift+7", Orden::PestanaConPerfil(6)),
    d("perfil_8", "ctrl+shift+8", Orden::PestanaConPerfil(7)),
    d("perfil_9", "ctrl+shift+9", Orden::PestanaConPerfil(8)),
    d("dividir_abajo_alterno", "", Orden::Dividir(Eje::Vertical)),
];

/// Interpreta un atajo escrito como `ctrl+shift+t`. Las teclas pueden llevar su nombre
/// en inglés (`Tab`, `PageUp`, `ArrowLeft`) o en español (`izquierda`, `mas`, `coma`).
/// Debe llevar `ctrl` o `alt`, para no quitarle al shell las teclas normales.
pub fn parsear(texto: &str) -> Result<(Modifiers, Key), String> {
    let mut modificadores = Modifiers::NONE;
    let mut tecla = None;
    for parte in texto.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match parte.to_lowercase().as_str() {
            "ctrl" | "control" => modificadores.ctrl = true,
            "shift" | "mayus" | "mayús" => modificadores.shift = true,
            "alt" => modificadores.alt = true,
            minuscula => {
                if tecla.replace(parsear_tecla(parte, minuscula)?).is_some() {
                    return Err(format!("«{texto}» tiene más de una tecla."));
                }
            }
        }
    }
    let tecla = tecla.ok_or_else(|| format!("«{texto}» no indica ninguna tecla."))?;
    if !modificadores.ctrl && !modificadores.alt {
        return Err(format!("«{texto}» debe incluir ctrl o alt."));
    }
    Ok((modificadores, tecla))
}

fn parsear_tecla(original: &str, minuscula: &str) -> Result<Key, String> {
    let alias = match minuscula {
        "mas" | "más" | "plus" => Some(Key::Plus),
        "menos" | "minus" => Some(Key::Minus),
        "igual" | "equals" => Some(Key::Equals),
        "coma" | "comma" => Some(Key::Comma),
        "punto" | "period" => Some(Key::Period),
        "izquierda" | "left" => Some(Key::ArrowLeft),
        "derecha" | "right" => Some(Key::ArrowRight),
        "arriba" | "up" => Some(Key::ArrowUp),
        "abajo" | "down" => Some(Key::ArrowDown),
        "retroceso" => Some(Key::Backspace),
        "suprimir" => Some(Key::Delete),
        "inicio" => Some(Key::Home),
        "fin" => Some(Key::End),
        "repag" | "pageup" => Some(Key::PageUp),
        "avpag" | "pagedown" => Some(Key::PageDown),
        "espacio" => Some(Key::Space),
        "intro" => Some(Key::Enter),
        _ => None,
    };
    if let Some(tecla) = alias {
        return Ok(tecla);
    }
    let mayuscula = original.to_uppercase();
    let capitalizada: String = original
        .chars()
        .enumerate()
        .map(|(i, c)| if i == 0 { c.to_ascii_uppercase() } else { c })
        .collect();
    [original, mayuscula.as_str(), capitalizada.as_str()]
        .into_iter()
        .find_map(Key::from_name)
        .ok_or_else(|| format!("La tecla «{original}» no existe."))
}

/// Comprueba la sección `[atajos]` de la configuración: nombres conocidos y atajos válidos.
pub fn validar(personalizados: &BTreeMap<String, String>) -> Result<(), String> {
    for (nombre, atajo) in personalizados {
        if !DEFINICIONES.iter().any(|d| d.nombre == nombre) {
            return Err(format!(
                "Configuración inválida: el atajo «{nombre}» no existe."
            ));
        }
        if !atajo.trim().is_empty() {
            parsear(atajo)
                .map_err(|e| format!("Configuración inválida en [atajos] {nombre}: {e}"))?;
        }
    }
    Ok(())
}

/// Atajos vigentes: los de fábrica con los cambios del usuario encima.
pub struct Tabla {
    entradas: Vec<(Modifiers, Key, Orden)>,
    /// (nombre, atajo en texto) de cada acción, para mostrarlos en Ajustes.
    vigentes: Vec<(&'static str, String)>,
}

impl Tabla {
    pub fn nueva(personalizados: &BTreeMap<String, String>) -> Self {
        let mut entradas = Vec::new();
        let mut vigentes = Vec::new();
        for definicion in DEFINICIONES {
            let texto = personalizados
                .get(definicion.nombre)
                .map_or(definicion.atajo, String::as_str)
                .trim();
            vigentes.push((definicion.nombre, texto.to_owned()));
            if let Ok((modificadores, tecla)) = parsear(texto) {
                entradas.push((modificadores, tecla, definicion.orden));
            }
        }
        // `consume_key` ignora Mayús y Alt de más: los atajos con más modificadores van primero
        // para que Ctrl+Mayús+Tab no lo consuma Ctrl+Tab.
        let peso = |m: Modifiers| usize::from(m.ctrl) + usize::from(m.shift) + usize::from(m.alt);
        entradas.sort_by_key(|(m, _, _)| std::cmp::Reverse(peso(*m)));
        Self { entradas, vigentes }
    }

    /// Órdenes pedidas en este cuadro; las teclas usadas se quitan de la entrada.
    pub fn consumir(&self, ctx: &egui::Context) -> Vec<Orden> {
        let mut ordenes = Vec::new();
        ctx.input_mut(|i| {
            for (modificadores, tecla, orden) in &self.entradas {
                if i.consume_key(*modificadores, *tecla) {
                    ordenes.push(*orden);
                }
            }
        });
        ordenes
    }

    /// Pares (nombre, atajo) para mostrar; el atajo vacío significa «sin asignar».
    pub fn vigentes(&self) -> &[(&'static str, String)] {
        &self.vigentes
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn todos_los_atajos_de_fabrica_son_validos_y_distintos() {
        let tabla = Tabla::nueva(&BTreeMap::new());
        let con_atajo = DEFINICIONES.iter().filter(|d| !d.atajo.is_empty()).count();
        assert_eq!(tabla.entradas.len(), con_atajo);
        let mut vistos = Vec::new();
        for (m, k, _) in &tabla.entradas {
            assert!(!vistos.contains(&(*m, *k)), "atajo repetido: {m:?} {k:?}");
            vistos.push((*m, *k));
        }
    }

    #[test]
    fn interpreta_nombres_en_espanol_e_ingles() {
        let (m, k) = parsear("Ctrl+Shift+Izquierda").unwrap();
        assert!(m.ctrl && m.shift && !m.alt);
        assert_eq!(k, Key::ArrowLeft);
        assert_eq!(parsear("alt+PageUp").unwrap().1, Key::PageUp);
        assert_eq!(parsear("ctrl+mas").unwrap().1, Key::Plus);
        assert_eq!(parsear("ctrl+t").unwrap().1, Key::T);
        assert_eq!(parsear("ctrl+7").unwrap().1, Key::Num7);
    }

    #[test]
    fn rechaza_atajos_peligrosos_o_mal_escritos() {
        assert!(
            parsear("t").is_err(),
            "sin ctrl ni alt quitaría la tecla al shell"
        );
        assert!(parsear("shift+t").is_err());
        assert!(parsear("ctrl+").is_err());
        assert!(parsear("ctrl+t+d").is_err());
        assert!(parsear("ctrl+nada").is_err());
    }

    #[test]
    fn el_usuario_cambia_o_quita_un_atajo() {
        let mut cambios = BTreeMap::new();
        cambios.insert("nueva_pestana".to_owned(), "ctrl+alt+n".to_owned());
        cambios.insert("ajustes".to_owned(), String::new());
        assert!(validar(&cambios).is_ok());
        let tabla = Tabla::nueva(&cambios);
        assert!(
            tabla
                .entradas
                .iter()
                .any(|(m, k, o)| *o == Orden::NuevaPestana && m.ctrl && m.alt && *k == Key::N)
        );
        assert!(!tabla.entradas.iter().any(|(_, _, o)| *o == Orden::Ajustes));
    }

    #[test]
    fn valida_nombres_y_atajos() {
        let mut cambios = BTreeMap::new();
        cambios.insert("no_existe".to_owned(), "ctrl+t".to_owned());
        assert!(validar(&cambios).unwrap_err().contains("no existe"));
        cambios.clear();
        cambios.insert("ajustes".to_owned(), "ctrl+nada".to_owned());
        assert!(validar(&cambios).is_err());
    }

    #[test]
    fn los_atajos_con_mas_modificadores_van_primero() {
        let tabla = Tabla::nueva(&BTreeMap::new());
        let posicion = |orden| {
            tabla
                .entradas
                .iter()
                .position(|(_, _, o)| *o == orden)
                .unwrap()
        };
        assert!(posicion(Orden::PestanaAnterior) < posicion(Orden::PestanaSiguiente));
    }
}
