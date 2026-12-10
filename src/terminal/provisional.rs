//! Intérprete mínimo y PROVISIONAL de la salida del shell.
//!
//! Solo existe para poder probar el PTY en la fase 2: entiende texto, saltos de
//! línea y las secuencias de cursor y borrado más comunes, e ignora el resto
//! (colores incluidos). La fase 3 lo reemplaza por un parser basado en `vte`.

use super::grilla::Grilla;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Estado {
    Normal,
    Escape,
    /// Dentro de `ESC [ ...`; acumula los parámetros hasta el byte final.
    Csi,
    /// Dentro de `ESC ] ...` (por ejemplo el título de la ventana).
    Osc,
    /// Tras `ESC (`, `ESC )` o `ESC #`: falta un carácter por descartar.
    EscapeUnMas,
}

pub struct InterpreteProvisional {
    estado: Estado,
    parametros: String,
    /// Bytes de un carácter UTF-8 que llegó cortado entre dos lecturas.
    pendiente: Vec<u8>,
    /// Respuestas que el shell espera recibir (por ejemplo la posición del cursor).
    respuestas: Vec<u8>,
}

impl InterpreteProvisional {
    pub fn nuevo() -> Self {
        Self {
            estado: Estado::Normal,
            parametros: String::new(),
            pendiente: Vec::new(),
            respuestas: Vec::new(),
        }
    }

    /// Bytes que hay que enviar de vuelta al shell; vacía la lista.
    pub fn tomar_respuestas(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.respuestas)
    }

    pub fn procesar(&mut self, grilla: &mut Grilla, bytes: &[u8]) {
        let mut datos = std::mem::take(&mut self.pendiente);
        datos.extend_from_slice(bytes);
        let mut resto: &[u8] = &datos;
        loop {
            match std::str::from_utf8(resto) {
                Ok(texto) => {
                    self.procesar_texto(grilla, texto);
                    break;
                }
                Err(error) => {
                    let (valido, despues) = resto.split_at(error.valid_up_to());
                    self.procesar_texto(grilla, &String::from_utf8_lossy(valido));
                    match error.error_len() {
                        Some(largo) => {
                            self.procesar_texto(grilla, "\u{fffd}");
                            resto = &despues[largo..];
                        }
                        None => {
                            self.pendiente = despues.to_vec();
                            break;
                        }
                    }
                }
            }
        }
    }

    fn procesar_texto(&mut self, grilla: &mut Grilla, texto: &str) {
        for c in texto.chars() {
            match self.estado {
                Estado::Normal => match c {
                    '\x1b' => self.estado = Estado::Escape,
                    '\n' => grilla.salto_linea(),
                    '\r' => grilla.cursor.0 = 0,
                    '\x08' => grilla.cursor.0 = grilla.cursor.0.saturating_sub(1),
                    '\t' => grilla.cursor.0 = ((grilla.cursor.0 / 8) + 1) * 8,
                    c if c.is_control() => {}
                    c => grilla.poner_caracter(c),
                },
                Estado::Escape => {
                    self.estado = match c {
                        '[' => {
                            self.parametros.clear();
                            Estado::Csi
                        }
                        ']' => Estado::Osc,
                        '(' | ')' | '#' => Estado::EscapeUnMas,
                        _ => Estado::Normal,
                    }
                }
                Estado::Csi => {
                    if ('@'..='~').contains(&c) {
                        self.aplicar_csi(grilla, c);
                        self.estado = Estado::Normal;
                    } else {
                        self.parametros.push(c);
                    }
                }
                Estado::Osc => match c {
                    '\x07' => self.estado = Estado::Normal,
                    '\x1b' => self.estado = Estado::Escape,
                    _ => {}
                },
                Estado::EscapeUnMas => self.estado = Estado::Normal,
            }
        }
    }

    fn aplicar_csi(&mut self, grilla: &mut Grilla, final_: char) {
        let numeros: Vec<usize> = self
            .parametros
            .trim_start_matches(['?', '>', '!'])
            .split(';')
            .map(|p| p.parse().unwrap_or(0))
            .collect();
        let primero = numeros.first().copied().unwrap_or(0);
        let paso = primero.max(1);
        let (columna, fila) = grilla.cursor;
        match final_ {
            'A' => grilla.mover_a(columna, fila.saturating_sub(paso)),
            'B' => grilla.mover_a(columna, fila + paso),
            'C' => grilla.mover_a(columna + paso, fila),
            'D' => grilla.mover_a(columna.saturating_sub(paso), fila),
            'G' => grilla.mover_a(paso - 1, fila),
            'H' | 'f' => {
                let f = numeros.first().copied().unwrap_or(1).max(1);
                let c = numeros.get(1).copied().unwrap_or(1).max(1);
                grilla.mover_a(c - 1, f - 1);
            }
            'J' => grilla.borrar_pantalla(primero),
            'K' => grilla.borrar_en_linea(primero),
            // Consulta de posición del cursor: ConPTY no continúa sin respuesta.
            'n' if primero == 6 => self
                .respuestas
                .extend_from_slice(format!("\x1b[{};{}R", fila + 1, columna + 1).as_bytes()),
            _ => {}
        }
    }
}
