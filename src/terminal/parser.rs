//! Emulador: traduce los bytes del shell (texto y secuencias de escape) en
//! operaciones sobre la grilla, usando `vte` para analizar las secuencias.

use vte::{Params, Perform};

use super::grilla::{Color, Estilo, Grilla, atributo};

pub struct Emulador {
    analizador: vte::Parser,
    /// Respuestas que el shell espera recibir (posición del cursor, atributos del dispositivo).
    respuestas: Vec<u8>,
}

impl Emulador {
    pub fn nuevo() -> Self {
        Self {
            analizador: vte::Parser::new(),
            respuestas: Vec::new(),
        }
    }

    pub fn procesar(&mut self, grilla: &mut Grilla, bytes: &[u8]) {
        let mut manejador = Manejador {
            grilla,
            respuestas: &mut self.respuestas,
        };
        self.analizador.advance(&mut manejador, bytes);
    }

    /// Bytes que hay que enviar de vuelta al shell; vacía la lista.
    pub fn tomar_respuestas(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.respuestas)
    }
}

struct Manejador<'a> {
    grilla: &'a mut Grilla,
    respuestas: &'a mut Vec<u8>,
}

/// Primer valor del parámetro `indice`, o `defecto` si falta o es 0.
fn parametro(valores: &[u16], indice: usize, defecto: usize) -> usize {
    match valores.get(indice) {
        Some(&v) if v != 0 => v as usize,
        _ => defecto,
    }
}

impl Perform for Manejador<'_> {
    fn print(&mut self, c: char) {
        self.grilla.poner_caracter(c);
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            0x0a..=0x0c => self.grilla.salto_linea(),
            0x0d => self.grilla.cursor.0 = 0,
            0x08 => self.grilla.cursor.0 = self.grilla.cursor.0.saturating_sub(1),
            0x09 => self.grilla.cursor.0 = (self.grilla.cursor.0 / 8 + 1) * 8,
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, intermedios: &[u8], _ignorar: bool, byte: u8) {
        if !intermedios.is_empty() {
            return;
        }
        match byte {
            b'7' => self.grilla.guardar_cursor(),
            b'8' => self.grilla.restaurar_cursor(),
            b'D' => self.grilla.salto_linea(),
            b'E' => {
                self.grilla.cursor.0 = 0;
                self.grilla.salto_linea();
            }
            b'M' => self.grilla.indice_inverso(),
            b'c' => self.grilla.reiniciar(),
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermedios: &[u8], _ignorar: bool, accion: char) {
        if intermedios == b"?" {
            self.modo_privado(params, accion);
            return;
        }
        if !intermedios.is_empty() {
            return;
        }
        if accion == 'm' {
            aplicar_sgr(&mut self.grilla.estilo_actual, params);
            return;
        }

        let valores: Vec<u16> = params.iter().map(|sub| sub[0]).collect();
        let n = parametro(&valores, 0, 1);
        let (columna, fila) = self.grilla.cursor;
        match accion {
            'A' => self.grilla.mover_a(columna, fila.saturating_sub(n)),
            'B' => self.grilla.mover_a(columna, fila + n),
            'C' => self.grilla.mover_a(columna + n, fila),
            'D' => self.grilla.mover_a(columna.saturating_sub(n), fila),
            'E' => self.grilla.mover_a(0, fila + n),
            'F' => self.grilla.mover_a(0, fila.saturating_sub(n)),
            'G' => self.grilla.mover_a(n - 1, fila),
            'd' => self.grilla.mover_a(columna, n - 1),
            'H' | 'f' => {
                let nueva_fila = parametro(&valores, 0, 1);
                let nueva_columna = parametro(&valores, 1, 1);
                self.grilla.mover_a(nueva_columna - 1, nueva_fila - 1);
            }
            'J' => self
                .grilla
                .borrar_pantalla(valores.first().copied().unwrap_or(0) as usize),
            'K' => self
                .grilla
                .borrar_en_linea(valores.first().copied().unwrap_or(0) as usize),
            'L' => self.grilla.insertar_lineas(n),
            'M' => self.grilla.eliminar_lineas(n),
            'P' => self.grilla.eliminar_caracteres(n),
            'X' => self.grilla.borrar_caracteres(n),
            '@' => self.grilla.insertar_blancos(n),
            'S' => (0..n).for_each(|_| self.grilla.desplazar_arriba()),
            'T' => (0..n).for_each(|_| self.grilla.desplazar_abajo()),
            's' => self.grilla.guardar_cursor(),
            'u' => self.grilla.restaurar_cursor(),
            // Consulta de posición del cursor: ConPTY no continúa sin respuesta.
            'n' if valores.first() == Some(&6) => self
                .respuestas
                .extend_from_slice(format!("\x1b[{};{}R", fila + 1, columna + 1).as_bytes()),
            // Atributos del dispositivo: se declara un terminal tipo VT100 con AVO.
            'c' if valores.first().copied().unwrap_or(0) == 0 => {
                self.respuestas.extend_from_slice(b"\x1b[?1;2c");
            }
            _ => {}
        }
    }
}

impl Manejador<'_> {
    /// Modos con prefijo `?` (`CSI ? n h` activa y `CSI ? n l` desactiva).
    fn modo_privado(&mut self, params: &Params, accion: char) {
        let activar = match accion {
            'h' => true,
            'l' => false,
            _ => return,
        };
        for sub in params.iter() {
            // Pantalla alterna (1049) y reporte de ratón llegan en la fase 6.
            match sub[0] {
                1 => self.grilla.teclas_cursor_aplicacion = activar,
                25 => self.grilla.cursor_visible = activar,
                2004 => self.grilla.pegado_con_corchetes = activar,
                _ => {}
            }
        }
    }
}

/// Aplica una secuencia SGR (`CSI ... m`) al estilo con el que se escribe.
fn aplicar_sgr(estilo: &mut Estilo, params: &Params) {
    let lista: Vec<&[u16]> = params.iter().collect();
    if lista.is_empty() {
        *estilo = Estilo::default();
        return;
    }

    let mut i = 0;
    while i < lista.len() {
        let sub = lista[i];
        match sub[0] {
            0 => *estilo = Estilo::default(),
            1 => estilo.atributos |= atributo::NEGRITA,
            2 => estilo.atributos |= atributo::TENUE,
            3 => estilo.atributos |= atributo::CURSIVA,
            4 if sub.get(1) == Some(&0) => estilo.atributos &= !atributo::SUBRAYADO,
            4 | 21 => estilo.atributos |= atributo::SUBRAYADO,
            7 => estilo.atributos |= atributo::INVERSO,
            9 => estilo.atributos |= atributo::TACHADO,
            22 => estilo.atributos &= !(atributo::NEGRITA | atributo::TENUE),
            23 => estilo.atributos &= !atributo::CURSIVA,
            24 => estilo.atributos &= !atributo::SUBRAYADO,
            27 => estilo.atributos &= !atributo::INVERSO,
            29 => estilo.atributos &= !atributo::TACHADO,
            n @ 30..=37 => estilo.primer_plano = Color::Indexado((n - 30) as u8),
            39 => estilo.primer_plano = Color::Predeterminado,
            n @ 40..=47 => estilo.fondo = Color::Indexado((n - 40) as u8),
            49 => estilo.fondo = Color::Predeterminado,
            n @ 90..=97 => estilo.primer_plano = Color::Indexado((n - 90 + 8) as u8),
            n @ 100..=107 => estilo.fondo = Color::Indexado((n - 100 + 8) as u8),
            n @ (38 | 48) => {
                let (color, usados) = leer_color(sub, &lista[i + 1..]);
                if let Some(color) = color {
                    if n == 38 {
                        estilo.primer_plano = color;
                    } else {
                        estilo.fondo = color;
                    }
                }
                i += usados;
            }
            _ => {}
        }
        i += 1;
    }
}

fn a_u8(valor: u16) -> u8 {
    valor.min(255) as u8
}

/// Lee un color de `38`/`48`, en forma con dos puntos (`38:2::r:g:b`) o con
/// punto y coma (`38;2;r;g;b`). Devuelve el color y cuántos parámetros extra consumió.
fn leer_color(sub: &[u16], siguientes: &[&[u16]]) -> (Option<Color>, usize) {
    if sub.len() > 1 {
        return match (sub[1], sub.len()) {
            (5, 3..) => (Some(Color::Indexado(a_u8(sub[2]))), 0),
            (2, 6..) => (
                Some(Color::Rgb(a_u8(sub[3]), a_u8(sub[4]), a_u8(sub[5]))),
                0,
            ),
            (2, 5) => (
                Some(Color::Rgb(a_u8(sub[2]), a_u8(sub[3]), a_u8(sub[4]))),
                0,
            ),
            _ => (None, 0),
        };
    }
    let valor = |k: usize| siguientes.get(k).map(|s| s[0]);
    match valor(0) {
        Some(5) => match valor(1) {
            Some(n) => (Some(Color::Indexado(a_u8(n))), 2),
            None => (None, siguientes.len()),
        },
        Some(2) => match (valor(1), valor(2), valor(3)) {
            (Some(r), Some(g), Some(b)) => (Some(Color::Rgb(a_u8(r), a_u8(g), a_u8(b))), 4),
            _ => (None, siguientes.len()),
        },
        _ => (None, 0),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn escribir(grilla: &mut Grilla, texto: &str) -> Emulador {
        let mut emulador = Emulador::nuevo();
        emulador.procesar(grilla, texto.as_bytes());
        emulador
    }

    fn fila_como_texto(grilla: &Grilla, fila: usize) -> String {
        (0..grilla.columnas)
            .map(|c| grilla.celda(c, fila).caracter)
            .collect::<String>()
            .trim_end()
            .to_owned()
    }

    #[test]
    fn texto_y_saltos_de_linea() {
        let mut g = Grilla::nueva(20, 5);
        escribir(&mut g, "hola\r\nmundo");
        assert_eq!(fila_como_texto(&g, 0), "hola");
        assert_eq!(fila_como_texto(&g, 1), "mundo");
        assert_eq!(g.cursor, (5, 1));
    }

    #[test]
    fn el_texto_largo_continua_en_la_linea_siguiente() {
        let mut g = Grilla::nueva(4, 3);
        escribir(&mut g, "abcdef");
        assert_eq!(fila_como_texto(&g, 0), "abcd");
        assert_eq!(fila_como_texto(&g, 1), "ef");
    }

    #[test]
    fn al_llenar_la_pantalla_se_desplaza_hacia_arriba() {
        let mut g = Grilla::nueva(5, 2);
        escribir(&mut g, "uno\r\ndos\r\ntres");
        assert_eq!(fila_como_texto(&g, 0), "dos");
        assert_eq!(fila_como_texto(&g, 1), "tres");
    }

    #[test]
    fn colores_indexados_y_reinicio() {
        let mut g = Grilla::nueva(10, 2);
        escribir(&mut g, "\x1b[31mA\x1b[1;42mB\x1b[0mC");
        assert_eq!(g.celda(0, 0).estilo.primer_plano, Color::Indexado(1));
        let b = g.celda(1, 0).estilo;
        assert_eq!(b.primer_plano, Color::Indexado(1));
        assert_eq!(b.fondo, Color::Indexado(2));
        assert!(b.tiene(atributo::NEGRITA));
        assert_eq!(g.celda(2, 0).estilo, Estilo::default());
    }

    #[test]
    fn colores_de_256_y_truecolor_con_punto_y_coma_y_dos_puntos() {
        let mut g = Grilla::nueva(10, 2);
        escribir(
            &mut g,
            "\x1b[38;5;196mA\x1b[38;2;1;2;3mB\x1b[48:2::10:20:30mC",
        );
        assert_eq!(g.celda(0, 0).estilo.primer_plano, Color::Indexado(196));
        assert_eq!(g.celda(1, 0).estilo.primer_plano, Color::Rgb(1, 2, 3));
        assert_eq!(g.celda(2, 0).estilo.fondo, Color::Rgb(10, 20, 30));
    }

    #[test]
    fn colores_brillantes_y_colores_predeterminados() {
        let mut g = Grilla::nueva(10, 2);
        escribir(&mut g, "\x1b[92mA\x1b[39;103mB");
        assert_eq!(g.celda(0, 0).estilo.primer_plano, Color::Indexado(10));
        assert_eq!(g.celda(1, 0).estilo.primer_plano, Color::Predeterminado);
        assert_eq!(g.celda(1, 0).estilo.fondo, Color::Indexado(11));
    }

    #[test]
    fn movimiento_absoluto_y_borrado_de_linea() {
        let mut g = Grilla::nueva(10, 3);
        escribir(&mut g, "abcdef\x1b[2;3Hxy\x1b[1;4H\x1b[K");
        assert_eq!(fila_como_texto(&g, 0), "abc");
        assert_eq!(fila_como_texto(&g, 1), "  xy");
    }

    #[test]
    fn borrar_toda_la_pantalla() {
        let mut g = Grilla::nueva(6, 2);
        escribir(&mut g, "hola\r\nmundo\x1b[2J");
        assert_eq!(fila_como_texto(&g, 0), "");
        assert_eq!(fila_como_texto(&g, 1), "");
    }

    #[test]
    fn responde_a_la_consulta_de_posicion_del_cursor() {
        let mut g = Grilla::nueva(10, 5);
        let mut emulador = escribir(&mut g, "ab\r\nc\x1b[6n");
        assert_eq!(emulador.tomar_respuestas(), b"\x1b[2;2R");
        assert!(emulador.tomar_respuestas().is_empty());
    }

    #[test]
    fn secuencias_cortadas_entre_lecturas_se_completan() {
        let mut g = Grilla::nueva(10, 2);
        let mut emulador = Emulador::nuevo();
        emulador.procesar(&mut g, b"\x1b[3");
        emulador.procesar(&mut g, b"1mA\xc3");
        emulador.procesar(&mut g, b"\xb1");
        assert_eq!(g.celda(0, 0).estilo.primer_plano, Color::Indexado(1));
        assert_eq!(g.celda(1, 0).caracter, 'ñ');
    }

    #[test]
    fn el_cursor_se_oculta_y_se_muestra() {
        let mut g = Grilla::nueva(10, 2);
        escribir(&mut g, "\x1b[?25l");
        assert!(!g.cursor_visible);
        escribir(&mut g, "\x1b[?25h");
        assert!(g.cursor_visible);
    }

    #[test]
    fn eliminar_e_insertar_caracteres() {
        let mut g = Grilla::nueva(8, 2);
        escribir(&mut g, "abcdef\x1b[1;2H\x1b[2P");
        assert_eq!(fila_como_texto(&g, 0), "adef");
        escribir(&mut g, "\x1b[1;2H\x1b[2@");
        assert_eq!(fila_como_texto(&g, 0), "a  def");
    }
}
