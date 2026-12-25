//! Traducción de eventos de teclado de egui a los bytes que espera un shell,
//! y a las acciones propias de la terminal (copiar, pegar, mover el historial).

use std::sync::Arc;

use eframe::egui::{ColorImage, Event, Key, Modifiers};

use crate::configuracion::Perfil;

/// Resultado de interpretar los eventos de un cuadro.
#[derive(Default)]
pub struct Entrada {
    /// Bytes que van directo al shell.
    pub bytes: Vec<u8>,
    /// Copiar la selección al portapapeles.
    pub copiar: bool,
    /// Textos pegados con Ctrl+V (egui ya leyó el portapapeles).
    pub pegar: Vec<String>,
    /// Imagen pegada con Ctrl+V (egui la entrega si el portapapeles no tiene texto).
    pub pegar_imagen: Option<Arc<ColorImage>>,
    /// Pegado pedido con Ctrl+Mayús+V: hay que leer el portapapeles.
    pub pegar_del_portapapeles: bool,
    /// Páginas que mover el historial: positivo hacia el pasado.
    pub paginas: isize,
}

/// Tecla con secuencia propia, según su forma de codificarse.
enum Especial {
    /// `ESC [ X` (o `ESC O X` en modo aplicación): flechas, Inicio y Fin.
    Cursor(char),
    /// `ESC O X`: F1 a F4.
    Ss3(char),
    /// `ESC [ n ~`: Insertar, Suprimir, RePág, AvPág y F5 a F12.
    Tilde(u8),
}

fn especial(tecla: Key) -> Option<Especial> {
    Some(match tecla {
        Key::ArrowUp => Especial::Cursor('A'),
        Key::ArrowDown => Especial::Cursor('B'),
        Key::ArrowRight => Especial::Cursor('C'),
        Key::ArrowLeft => Especial::Cursor('D'),
        Key::Home => Especial::Cursor('H'),
        Key::End => Especial::Cursor('F'),
        Key::F1 => Especial::Ss3('P'),
        Key::F2 => Especial::Ss3('Q'),
        Key::F3 => Especial::Ss3('R'),
        Key::F4 => Especial::Ss3('S'),
        Key::Insert => Especial::Tilde(2),
        Key::Delete => Especial::Tilde(3),
        Key::PageUp => Especial::Tilde(5),
        Key::PageDown => Especial::Tilde(6),
        Key::F5 => Especial::Tilde(15),
        Key::F6 => Especial::Tilde(17),
        Key::F7 => Especial::Tilde(18),
        Key::F8 => Especial::Tilde(19),
        Key::F9 => Especial::Tilde(20),
        Key::F10 => Especial::Tilde(21),
        Key::F11 => Especial::Tilde(23),
        Key::F12 => Especial::Tilde(24),
        _ => return None,
    })
}

/// Valor xterm de los modificadores: 1 = ninguno, +1 Mayús, +2 Alt, +4 Ctrl.
fn modificador(m: Modifiers) -> u8 {
    1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl)
}

fn codificar(tecla: Especial, mods: u8, cursor_aplicacion: bool) -> String {
    match (tecla, mods) {
        (Especial::Cursor(c), 1) if cursor_aplicacion => format!("\x1bO{c}"),
        (Especial::Cursor(c), 1) => format!("\x1b[{c}"),
        (Especial::Ss3(c), 1) => format!("\x1bO{c}"),
        (Especial::Cursor(c) | Especial::Ss3(c), m) => format!("\x1b[1;{m}{c}"),
        (Especial::Tilde(n), 1) => format!("\x1b[{n}~"),
        (Especial::Tilde(n), m) => format!("\x1b[{n};{m}~"),
    }
}

fn procesar_tecla(
    entrada: &mut Entrada,
    tecla: Key,
    m: Modifiers,
    cursor_aplicacion: bool,
    retroceso: Retroceso,
) {
    if m.ctrl && m.shift && !m.alt {
        match tecla {
            Key::C => {
                entrada.copiar = true;
                return;
            }
            Key::V => {
                entrada.pegar_del_portapapeles = true;
                return;
            }
            _ => {}
        }
    }
    if m.shift && !m.ctrl && !m.alt {
        match tecla {
            Key::PageUp => {
                entrada.paginas += 1;
                return;
            }
            Key::PageDown => {
                entrada.paginas -= 1;
                return;
            }
            _ => {}
        }
    }

    if let Some(especial) = especial(tecla) {
        let secuencia = codificar(especial, modificador(m), cursor_aplicacion);
        entrada.bytes.extend_from_slice(secuencia.as_bytes());
        return;
    }

    match tecla {
        // Mayús+Intro o Alt+Intro: salto de línea sin enviar (Claude Code, PSReadLine, readline).
        Key::Enter if m.shift || m.alt => entrada.bytes.extend_from_slice(&[0x1b, b'\r']),
        Key::Enter => entrada.bytes.push(b'\r'),
        Key::Backspace if m.ctrl => entrada.bytes.push(retroceso.con_ctrl),
        Key::Backspace if m.alt => entrada.bytes.extend_from_slice(&[0x1b, 0x7f]),
        Key::Backspace => entrada.bytes.push(retroceso.solo),
        Key::Tab if m.shift => entrada.bytes.extend_from_slice(b"\x1b[Z"),
        Key::Tab => entrada.bytes.push(b'\t'),
        Key::Escape => entrada.bytes.push(0x1b),
        Key::Space if m.ctrl => entrada.bytes.push(0),
        _ => {
            let nombre = tecla.name();
            if m.ctrl && !m.alt {
                if let [letra @ b'A'..=b'Z'] = nombre.as_bytes() {
                    entrada.bytes.push(letra - b'A' + 1);
                    return;
                }
                let control = match tecla {
                    Key::OpenBracket => 0x1b,
                    Key::Backslash => 0x1c,
                    Key::CloseBracket => 0x1d,
                    Key::Num6 if m.shift => 0x1e,
                    Key::Minus if m.shift => 0x1f,
                    Key::Slash => 0x1f,
                    _ => return,
                };
                entrada.bytes.push(control);
            }
        }
    }
}

/// `pwsh` de `C:\...\pwsh.exe`; vacío si el perfil usa el shell del sistema.
pub fn nombre_de_shell(programa: &str) -> String {
    std::path::Path::new(programa.trim())
        .file_stem()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Lo que envía la tecla Retroceso, sola y con Ctrl (borrar una palabra).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Retroceso {
    pub solo: u8,
    pub con_ctrl: u8,
}

impl Retroceso {
    /// PowerShell y cmd esperan `^H` para borrar una palabra, como en Windows Terminal; los shells
    /// de Unix, `^W`. Muchos servidores telnet solo borran con `^H`: ahí las dos se intercambian.
    pub fn de(perfil: &Perfil) -> Self {
        if perfil.envia_ctrl_h() {
            return Self {
                solo: 0x08,
                con_ctrl: 0x7f,
            };
        }
        let nombre = nombre_de_shell(&perfil.programa);
        let de_windows = matches!(nombre.as_str(), "pwsh" | "powershell" | "cmd")
            || (nombre.is_empty() && cfg!(windows));
        Self {
            solo: 0x7f,
            con_ctrl: if de_windows { 0x08 } else { 0x17 },
        }
    }
}

/// Interpreta los eventos de un cuadro. `hay_seleccion` decide si Ctrl+C copia o
/// interrumpe; `cursor_aplicacion` es el modo 1 que activan programas como `less`.
pub fn interpretar(
    eventos: &[Event],
    hay_seleccion: bool,
    cursor_aplicacion: bool,
    retroceso: Retroceso,
) -> Entrada {
    let mut entrada = Entrada::default();
    // Alt + carácter es ESC y el carácter, que llega como texto justo después de la tecla.
    let mut con_alt = false;
    for evento in eventos {
        let tras_alt = std::mem::take(&mut con_alt);
        if let Event::Key {
            pressed: true,
            modifiers,
            ..
        } = evento
        {
            con_alt = modifiers.alt && !modifiers.ctrl;
        }
        match evento {
            Event::Text(texto) if tras_alt => {
                entrada.bytes.push(0x1b);
                entrada.bytes.extend_from_slice(texto.as_bytes());
            }
            Event::Text(texto) => entrada.bytes.extend_from_slice(texto.as_bytes()),
            Event::Paste(texto) => entrada.pegar.push(texto.clone()),
            Event::PasteImage(imagen) => entrada.pegar_imagen = Some(Arc::clone(imagen)),
            // egui convierte Ctrl+C en `Copy` y Ctrl+X en `Cut`.
            Event::Copy if hay_seleccion => entrada.copiar = true,
            Event::Copy => entrada.bytes.push(0x03),
            Event::Cut => entrada.bytes.push(0x18),
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => procesar_tecla(&mut entrada, *key, *modifiers, cursor_aplicacion, retroceso),
            _ => {}
        }
    }
    entrada
}

/// Prepara un texto pegado: saltos de línea como Enter (`\r`), sin caracteres de
/// control (un `ESC` pegado podría ejecutar comandos) y, si el programa lo pidió,
/// envuelto entre las marcas de pegado.
pub fn preparar_pegado(texto: &str, con_corchetes: bool) -> Vec<u8> {
    let mut limpio = String::with_capacity(texto.len());
    let mut caracteres = texto.chars().peekable();
    while let Some(c) = caracteres.next() {
        match c {
            '\r' => {
                if caracteres.peek() == Some(&'\n') {
                    caracteres.next();
                }
                limpio.push('\r');
            }
            '\n' => limpio.push('\r'),
            '\t' => limpio.push('\t'),
            c if c.is_control() => {}
            c => limpio.push(c),
        }
    }
    if con_corchetes {
        format!("\x1b[200~{limpio}\x1b[201~").into_bytes()
    } else {
        limpio.into_bytes()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::configuracion::Conexion;

    const UNIX: Retroceso = Retroceso {
        solo: 0x7f,
        con_ctrl: 0x17,
    };
    const WINDOWS: Retroceso = Retroceso {
        solo: 0x7f,
        con_ctrl: 0x08,
    };

    fn tecla(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn sin_modificadores() -> Modifiers {
        Modifiers::NONE
    }

    #[test]
    fn el_pegado_normaliza_saltos_y_quita_controles() {
        assert_eq!(preparar_pegado("a\r\nb\nc\x1b[31m", false), b"a\rb\rc[31m");
    }

    #[test]
    fn el_pegado_se_envuelve_si_el_programa_lo_pide() {
        assert_eq!(
            preparar_pegado("hola", true),
            b"\x1b[200~hola\x1b[201~".to_vec()
        );
    }

    #[test]
    fn las_flechas_cambian_con_el_modo_aplicacion_y_los_modificadores() {
        let arriba = [tecla(Key::ArrowUp, sin_modificadores())];
        assert_eq!(interpretar(&arriba, false, false, UNIX).bytes, b"\x1b[A");
        assert_eq!(interpretar(&arriba, false, true, UNIX).bytes, b"\x1bOA");
        let con_ctrl = [tecla(Key::ArrowUp, Modifiers::CTRL)];
        assert_eq!(
            interpretar(&con_ctrl, false, true, UNIX).bytes,
            b"\x1b[1;5A"
        );
    }

    #[test]
    fn teclas_de_funcion() {
        let f1 = [tecla(Key::F1, sin_modificadores())];
        assert_eq!(interpretar(&f1, false, false, UNIX).bytes, b"\x1bOP");
        let f5 = [tecla(Key::F5, sin_modificadores())];
        assert_eq!(interpretar(&f5, false, false, UNIX).bytes, b"\x1b[15~");
        let mayus_f5 = [tecla(Key::F5, Modifiers::SHIFT)];
        assert_eq!(
            interpretar(&mayus_f5, false, false, UNIX).bytes,
            b"\x1b[15;2~"
        );
    }

    #[test]
    fn ctrl_c_copia_con_seleccion_y_interrumpe_sin_ella() {
        let eventos = [Event::Copy];
        let con = interpretar(&eventos, true, false, UNIX);
        assert!(con.copiar && con.bytes.is_empty());
        let sin = interpretar(&eventos, false, false, UNIX);
        assert!(!sin.copiar);
        assert_eq!(sin.bytes, [0x03]);
    }

    #[test]
    fn ctrl_mayus_c_y_v_son_acciones_no_bytes() {
        let m = Modifiers::CTRL | Modifiers::SHIFT;
        let copiar = interpretar(&[tecla(Key::C, m)], false, false, UNIX);
        assert!(copiar.copiar && copiar.bytes.is_empty());
        let pegar = interpretar(&[tecla(Key::V, m)], false, false, UNIX);
        assert!(pegar.pegar_del_portapapeles && pegar.bytes.is_empty());
    }

    #[test]
    fn alt_mas_letra_envia_escape_y_la_letra() {
        let eventos = [tecla(Key::B, Modifiers::ALT), Event::Text("b".into())];
        assert_eq!(interpretar(&eventos, false, false, UNIX).bytes, b"\x1bb");
    }

    #[test]
    fn alt_con_signos_y_ctrl_con_corchetes() {
        let eventos = [tecla(Key::Period, Modifiers::ALT), Event::Text(".".into())];
        assert_eq!(interpretar(&eventos, false, false, UNIX).bytes, b"\x1b.");
        let eventos = [
            tecla(Key::OpenBracket, Modifiers::CTRL),
            tecla(Key::Backslash, Modifiers::CTRL),
            tecla(Key::CloseBracket, Modifiers::CTRL),
        ];
        assert_eq!(
            interpretar(&eventos, false, false, UNIX).bytes,
            [0x1b, 0x1c, 0x1d]
        );
    }

    #[test]
    fn ctrl_mas_letra_envia_el_caracter_de_control() {
        let eventos = [tecla(Key::Z, Modifiers::CTRL)];
        assert_eq!(interpretar(&eventos, false, false, UNIX).bytes, [0x1a]);
    }

    #[test]
    fn mayus_intro_envia_escape_y_retorno() {
        let mayus = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        let con = interpretar(&[tecla(Key::Enter, mayus)], false, false, UNIX);
        assert_eq!(con.bytes, b"\x1b\r");
        let sin = interpretar(&[tecla(Key::Enter, Modifiers::NONE)], false, false, UNIX);
        assert_eq!(sin.bytes, b"\r");
    }

    #[test]
    fn ctrl_retroceso_borra_una_palabra_segun_el_shell() {
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        };
        let evento = [tecla(Key::Backspace, ctrl)];
        assert_eq!(interpretar(&evento, false, false, WINDOWS).bytes, [0x08]);
        assert_eq!(interpretar(&evento, false, false, UNIX).bytes, [0x17]);
        let de = |programa: &str, conexion| {
            Retroceso::de(&Perfil {
                programa: programa.to_owned(),
                conexion,
                ..Perfil::default()
            })
        };
        assert_eq!(de("C:/Archivos/pwsh.exe", Conexion::Programa), WINDOWS);
        assert_eq!(de("/bin/bash", Conexion::Programa), UNIX);
        let telnet = de("", Conexion::Telnet);
        assert_eq!((telnet.solo, telnet.con_ctrl), (0x08, 0x7f));
        // Retroceso sin Ctrl sigue siendo DEL.
        let simple = [tecla(Key::Backspace, Modifiers::NONE)];
        assert_eq!(interpretar(&simple, false, false, UNIX).bytes, [0x7f]);
    }

    #[test]
    fn mayus_repag_mueve_el_historial() {
        let eventos = [
            tecla(Key::PageUp, Modifiers::SHIFT),
            tecla(Key::PageUp, Modifiers::SHIFT),
            tecla(Key::PageDown, Modifiers::SHIFT),
        ];
        let entrada = interpretar(&eventos, false, false, UNIX);
        assert_eq!(entrada.paginas, 1);
        assert!(entrada.bytes.is_empty());
    }
}
