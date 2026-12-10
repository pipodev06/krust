//! Traducción de eventos de teclado de egui a los bytes que espera un shell.

use eframe::egui::{Event, Key};

pub fn bytes_de_eventos(eventos: &[Event]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for evento in eventos {
        match evento {
            Event::Text(texto) => bytes.extend_from_slice(texto.as_bytes()),
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                if modifiers.ctrl && !modifiers.alt {
                    let nombre = key.name();
                    if let [letra @ b'A'..=b'Z'] = nombre.as_bytes() {
                        bytes.push(letra - b'A' + 1);
                        continue;
                    }
                }
                let secuencia: &[u8] = match key {
                    Key::Enter => b"\r",
                    Key::Backspace => &[0x7f],
                    Key::Tab if modifiers.shift => b"\x1b[Z",
                    Key::Tab => b"\t",
                    Key::Escape => &[0x1b],
                    Key::ArrowUp => b"\x1b[A",
                    Key::ArrowDown => b"\x1b[B",
                    Key::ArrowRight => b"\x1b[C",
                    Key::ArrowLeft => b"\x1b[D",
                    Key::Home => b"\x1b[H",
                    Key::End => b"\x1b[F",
                    Key::Insert => b"\x1b[2~",
                    Key::Delete => b"\x1b[3~",
                    // Mayús+RePág y Mayús+AvPág mueven el historial, no van al shell.
                    Key::PageUp | Key::PageDown if modifiers.shift => continue,
                    Key::PageUp => b"\x1b[5~",
                    Key::PageDown => b"\x1b[6~",
                    _ => continue,
                };
                bytes.extend_from_slice(secuencia);
            }
            _ => {}
        }
    }
    bytes
}

/// Páginas que el usuario pidió mover el historial con Mayús+RePág (+1) o Mayús+AvPág (-1).
pub fn paginas_de_historial(eventos: &[Event]) -> isize {
    eventos
        .iter()
        .map(|evento| match evento {
            Event::Key {
                key: Key::PageUp,
                pressed: true,
                modifiers,
                ..
            } if modifiers.shift => 1,
            Event::Key {
                key: Key::PageDown,
                pressed: true,
                modifiers,
                ..
            } if modifiers.shift => -1,
            _ => 0,
        })
        .sum()
}
