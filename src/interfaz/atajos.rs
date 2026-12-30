//! Atajos de teclado de la aplicación: valores por defecto y los que el usuario cambia
//! en la sección `[atajos]` de `config.toml`.

use std::collections::BTreeMap;

use eframe::egui::{self, Key, Modifiers};

use super::disposicion::{Direccion, Eje};

/// Lo que puede pedir un atajo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Orden {
    NuevaPestana,
    /// Vuelve a abrir la última pestaña cerrada.
    Reabrir,
    Dividir(Eje),
    CerrarPanel,
    PestanaSiguiente,
    PestanaAnterior,
    /// Mueve la pestaña activa un lugar: -1 a la izquierda, 1 a la derecha.
    MoverPestana(i8),
    Foco(Direccion),
    /// Pestaña con lo que gastan los programas.
    Monitor,
    /// Los puertos del equipo, en el Monitor.
    Puertos,
    Ajustes,
    /// Abre la búsqueda en el panel con el foco.
    Buscar,
    /// Muestra u oculta el panel lateral.
    Lateral,
    /// Lleva el teclado al panel lateral.
    TecladoEnLateral,
    /// Abre la paleta de comandos.
    Paleta,
    /// Ocupa toda la pestaña con el panel enfocado, o vuelve a repartirla.
    Ampliar,
    /// Lo que se escribe va a todos los paneles de la pestaña.
    EscribirEnTodos,
    /// Los comandos con nombre que escribió el usuario.
    ComandosGuardados,
    /// Empieza o deja de guardar en un archivo lo que sale en el panel con el foco.
    GuardarSalida,
    /// Traer las conexiones de PuTTY y MobaXterm.
    Importar,
    /// Pide un nombre nuevo para la pestaña activa.
    Renombrar,
    /// Lleva la pestaña activa a una ventana nueva.
    Separar,
    /// Va al siguiente agente que terminó o pide permiso.
    SiguienteAgente,
    Avisos,
    /// Llaves y servidores SSH.
    Ssh,
    /// Abre una ventana con permisos de administrador en la carpeta actual.
    Administrador,
    /// Salta al prompt anterior (-1) o al siguiente (1) según las marcas del shell.
    Marca(i8),
    /// Selecciona y copia la salida del último comando.
    CopiarSalida,
    /// Oculta la salida del último comando terminado, o la vuelve a mostrar.
    PlegarSalida,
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
    d("nueva_pestana", "ctrl+shift+intro", Orden::NuevaPestana),
    d("reabrir_pestana", "ctrl+shift+t", Orden::Reabrir),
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
    d("monitor", "ctrl+shift+m", Orden::Monitor),
    d("avisos", "", Orden::Avisos),
    d("gestor_ssh", "", Orden::Ssh),
    d("puertos", "", Orden::Puertos),
    d("ventana_administrador", "", Orden::Administrador),
    d("buscar", "ctrl+shift+f", Orden::Buscar),
    d("panel_lateral", "ctrl+shift+b", Orden::Lateral),
    d(
        "teclado_en_lateral",
        "ctrl+shift+l",
        Orden::TecladoEnLateral,
    ),
    d("paleta_comandos", "ctrl+shift+p", Orden::Paleta),
    d("ampliar_panel", "ctrl+shift+z", Orden::Ampliar),
    d("escribir_en_todos", "ctrl+shift+x", Orden::EscribirEnTodos),
    d("comandos_guardados", "", Orden::ComandosGuardados),
    d("guardar_salida", "", Orden::GuardarSalida),
    d("importar_conexiones", "", Orden::Importar),
    d("renombrar_pestana", "ctrl+shift+r", Orden::Renombrar),
    d("separar_pestana", "ctrl+shift+n", Orden::Separar),
    d("siguiente_agente", "ctrl+shift+a", Orden::SiguienteAgente),
    d("prompt_anterior", "ctrl+alt+arriba", Orden::Marca(-1)),
    d("prompt_siguiente", "ctrl+alt+abajo", Orden::Marca(1)),
    d("copiar_salida", "ctrl+shift+o", Orden::CopiarSalida),
    d("plegar_salida", "ctrl+shift+j", Orden::PlegarSalida),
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
];

/// Una acción con atajo, para mostrarla y editarla en Ajustes.
pub struct Accion {
    pub nombre: &'static str,
    pub etiqueta: String,
    pub de_fabrica: &'static str,
}

pub fn acciones() -> Vec<Accion> {
    DEFINICIONES
        .iter()
        .map(|d| Accion {
            nombre: d.nombre,
            etiqueta: match d.orden {
                Orden::PestanaConPerfil(n) => format!("Nueva pestaña con el perfil {}", n + 1),
                Orden::Paleta => "Abrir la paleta de comandos".to_owned(),
                orden => {
                    let texto = etiqueta(orden).unwrap_or(d.nombre);
                    if d.nombre.ends_with("_alterno") {
                        format!("{texto} (alternativo)")
                    } else {
                        texto.to_owned()
                    }
                }
            },
            de_fabrica: d.atajo,
        })
        .collect()
}

/// Atajo vigente de una acción, como se escribe en la configuración; vacío si no tiene.
pub fn vigente<'a>(personalizados: &'a BTreeMap<String, String>, accion: &Accion) -> &'a str {
    personalizados
        .get(accion.nombre)
        .map_or(accion.de_fabrica, String::as_str)
        .trim()
}

/// `texto` con el atajo de esa acción entre paréntesis, si tiene.
pub fn con_atajo(personalizados: &BTreeMap<String, String>, nombre: &str, texto: &str) -> String {
    let acciones = acciones();
    let accion = acciones.iter().find(|a| a.nombre == nombre);
    match accion.map_or("", |a| vigente(personalizados, a)) {
        "" => texto.to_owned(),
        teclas => format!("{texto} ({})", mostrar_atajo(teclas)),
    }
}

/// Escribe una combinación de teclas como la entiende `parsear`.
pub fn escribir(m: Modifiers, tecla: Key) -> String {
    let mut texto = String::new();
    for (activo, nombre) in [(m.ctrl, "ctrl+"), (m.alt, "alt+"), (m.shift, "shift+")] {
        if activo {
            texto.push_str(nombre);
        }
    }
    texto + &tecla.name().to_lowercase()
}

/// Nombre legible de una orden para la paleta de comandos. `None` si no se ofrece allí.
fn etiqueta(orden: Orden) -> Option<&'static str> {
    Some(match orden {
        Orden::NuevaPestana => "Nueva pestaña",
        Orden::Reabrir => "Reabrir la última pestaña cerrada",
        Orden::Dividir(Eje::Horizontal) => "Dividir el panel a la derecha",
        Orden::Dividir(Eje::Vertical) => "Dividir el panel hacia abajo",
        Orden::CerrarPanel => "Cerrar el panel",
        Orden::PestanaSiguiente => "Ir a la pestaña siguiente",
        Orden::PestanaAnterior => "Ir a la pestaña anterior",
        Orden::MoverPestana(-1) => "Mover la pestaña a la izquierda",
        Orden::MoverPestana(_) => "Mover la pestaña a la derecha",
        Orden::Foco(Direccion::Izquierda) => "Foco al panel de la izquierda",
        Orden::Foco(Direccion::Derecha) => "Foco al panel de la derecha",
        Orden::Foco(Direccion::Arriba) => "Foco al panel de arriba",
        Orden::Foco(Direccion::Abajo) => "Foco al panel de abajo",
        Orden::Monitor => "Monitor de procesador y memoria",
        Orden::Avisos => "Ver los avisos",
        Orden::Puertos => "Puertos del equipo",
        Orden::Ssh => "Gestor de SSH: llaves y servidores",
        Orden::Administrador => "Abrir una ventana como administrador",
        Orden::Ajustes => "Abrir los ajustes",
        Orden::Buscar => "Buscar en el historial",
        Orden::Lateral => "Mostrar u ocultar el panel lateral",
        Orden::TecladoEnLateral => "Usar el teclado en el panel lateral",
        Orden::Renombrar => "Renombrar la pestaña",
        Orden::Separar => "Mover la pestaña a una ventana nueva",
        Orden::SiguienteAgente => "Ir al agente que te espera",
        Orden::EscribirEnTodos => "Escribir en todos los paneles a la vez",
        Orden::ComandosGuardados => "Comandos guardados: usar, agregar y editar",
        Orden::GuardarSalida => "Guardar la salida en un archivo, o dejar de hacerlo",
        Orden::Importar => "Importar conexiones de PuTTY o MobaXterm",
        Orden::Ampliar => "Ampliar o restaurar el panel",
        Orden::Marca(-1) => "Ir al prompt anterior",
        Orden::Marca(_) => "Ir al prompt siguiente",
        Orden::CopiarSalida => "Copiar la salida del último comando",
        Orden::PlegarSalida => "Plegar o desplegar la última salida",
        Orden::Zoom(1) => "Aumentar la fuente",
        Orden::Zoom(-1) => "Reducir la fuente",
        Orden::Zoom(_) => "Restablecer el tamaño de la fuente",
        Orden::Paleta | Orden::PestanaConPerfil(_) => return None,
    })
}

/// Atajo escrito como en la configuración, mostrado a la manera de Windows: `Ctrl+Mayús+T`.
pub fn mostrar_atajo(texto: &str) -> String {
    texto
        .split('+')
        .map(|parte| match parte.trim().to_lowercase().as_str() {
            "ctrl" | "control" => "Ctrl".to_owned(),
            "shift" | "mayus" | "mayús" => "Mayús".to_owned(),
            "alt" => "Alt".to_owned(),
            "pageup" | "repag" => "RePág".to_owned(),
            "pagedown" | "avpag" => "AvPág".to_owned(),
            "mas" | "plus" => "Más".to_owned(),
            "minus" => "Menos".to_owned(),
            "equals" => "Igual".to_owned(),
            "comma" => "Coma".to_owned(),
            "period" => "Punto".to_owned(),
            "left" => "Izquierda".to_owned(),
            "right" => "Derecha".to_owned(),
            "up" => "Arriba".to_owned(),
            "down" => "Abajo".to_owned(),
            "space" => "Espacio".to_owned(),
            "enter" => "Intro".to_owned(),
            otra => {
                let mut letras = otra.chars();
                letras
                    .next()
                    .map(|c| c.to_uppercase().chain(letras).collect())
                    .unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Órdenes que ofrece la paleta de comandos, con su nombre y el atajo vigente.
pub fn comandos(personalizados: &BTreeMap<String, String>) -> Vec<(Orden, &'static str, String)> {
    let mut lista = Vec::new();
    for definicion in DEFINICIONES {
        if definicion.nombre.ends_with("_alterno") {
            continue;
        }
        let Some(nombre) = etiqueta(definicion.orden) else {
            continue;
        };
        let atajo = personalizados
            .get(definicion.nombre)
            .map_or(definicion.atajo, String::as_str)
            .trim();
        lista.push((definicion.orden, nombre, mostrar_atajo(atajo)));
    }
    lista
}

/// Atajo vigente de una orden, para mostrarlo; vacío si no tiene.
pub fn atajo_de(personalizados: &BTreeMap<String, String>, orden: Orden) -> String {
    DEFINICIONES
        .iter()
        .find(|d| d.orden == orden)
        .map(|d| {
            let atajo = personalizados.get(d.nombre).map_or(d.atajo, String::as_str);
            mostrar_atajo(atajo.trim())
        })
        .unwrap_or_default()
}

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
}

impl Tabla {
    pub fn nueva(personalizados: &BTreeMap<String, String>) -> Self {
        let mut entradas = Vec::new();
        let mut propios = Vec::new();
        for definicion in DEFINICIONES {
            let texto = personalizados
                .get(definicion.nombre)
                .map_or(definicion.atajo, String::as_str)
                .trim();
            if let Ok((modificadores, tecla)) = parsear(texto) {
                entradas.push((modificadores, tecla, definicion.orden));
                propios.push(personalizados.contains_key(definicion.nombre));
            }
        }
        // `consume_key` ignora Mayús y Alt de más: los atajos con más modificadores van primero
        // para que Ctrl+Mayús+Tab no lo consuma Ctrl+Tab.
        let peso = |m: Modifiers| usize::from(m.ctrl) + usize::from(m.shift) + usize::from(m.alt);
        // Y si dos coinciden, gana el que eligió el usuario.
        let mut entradas: Vec<_> = propios.into_iter().zip(entradas).collect();
        entradas.sort_by_key(|(propio, (m, _, _))| std::cmp::Reverse((peso(*m), *propio)));
        Self {
            entradas: entradas.into_iter().map(|(_, e)| e).collect(),
        }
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
            // Con Mayús, la fila de números escribe otros símbolos según el teclado (`!`, `"`):
            // para los números cuenta la tecla física.
            for (modificadores, tecla, orden) in &self.entradas {
                let es_numero = tecla.name().parse::<u8>().is_ok();
                let pulsada = |e: &egui::Event| {
                    matches!(e, egui::Event::Key { physical_key: Some(fisica), pressed: true, modifiers: m, .. }
                        if fisica == tecla
                            && (m.ctrl, m.shift, m.alt)
                                == (modificadores.ctrl, modificadores.shift, modificadores.alt))
                };
                if es_numero && let Some(n) = i.events.iter().position(pulsada) {
                    i.events.remove(n);
                    ordenes.push(*orden);
                }
            }
        });
        ordenes
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_guia_tiene_todos_los_atajos() {
        let guia = include_str!("../../CONFIGURACION.md");
        for d in DEFINICIONES {
            let atajo = match d.atajo {
                "" => "sin atajo".to_owned(),
                atajo => format!("`{atajo}`"),
            };
            let fila = format!("| `{}` | {atajo} |", d.nombre);
            assert!(guia.contains(&fila), "falta en CONFIGURACION.md: {fila}");
        }
    }

    #[test]
    fn una_combinacion_pulsada_se_escribe_y_se_vuelve_a_leer() {
        let m = Modifiers::CTRL | Modifiers::SHIFT;
        for &tecla in Key::ALL {
            let texto = escribir(m, tecla);
            // Una tecla sin nombre utilizable debe rechazarse, nunca confundirse con otra.
            if let Ok(leido) = parsear(&texto) {
                assert_eq!(
                    (leido.0.ctrl, leido.0.shift, leido.1),
                    (true, true, tecla),
                    "{texto}"
                );
            }
        }
        for tecla in [
            Key::T,
            Key::Num1,
            Key::ArrowLeft,
            Key::PageUp,
            Key::Comma,
            Key::F5,
            Key::Tab,
        ] {
            assert!(parsear(&escribir(m, tecla)).is_ok(), "{tecla:?}");
        }
    }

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
