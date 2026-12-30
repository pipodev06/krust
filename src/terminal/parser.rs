//! Emulador: traduce los bytes del shell (texto y secuencias de escape) en
//! operaciones sobre la grilla, usando `vte` para analizar las secuencias.

use vte::{Params, Perform};

use super::grilla::{Color, Estilo, FormaCursor, Grilla, ModoRaton, atributo};

/// Color como (rojo, verde, azul).
pub type Rgb = (u8, u8, u8);

pub struct Emulador {
    analizador: vte::Parser,
    /// Respuestas que el shell espera recibir (posición del cursor, atributos del dispositivo).
    respuestas: Vec<u8>,
    /// Colores de texto y de fondo del tema, para contestar a las consultas OSC 10 y 11.
    pub colores_tema: (Rgb, Rgb),
    /// Bytes recibidos desde la última secuencia completa.
    pendientes: usize,
    tramo: Vec<u8>,
    recien_borrada: bool,
}

/// Máximo que puede ocupar una secuencia sin terminar. `vte` la guarda en memoria sin tope; esto
/// deja pasar el mayor OSC 52 admitido (1 MiB, que en base64 son 1,4).
const MAXIMO_PENDIENTE: usize = 2 << 20;

/// Lo que se contesta, como mucho, a cada trozo de salida.
const MAXIMO_RESPUESTAS: usize = 16 << 10;

impl Emulador {
    pub fn nuevo() -> Self {
        Self {
            analizador: vte::Parser::new(),
            respuestas: Vec::new(),
            colores_tema: ((229, 231, 235), (17, 24, 39)),
            pendientes: 0,
            tramo: Vec::new(),
            recien_borrada: false,
        }
    }

    pub fn procesar(&mut self, grilla: &mut Grilla, bytes: &[u8]) {
        let mut manejador = Manejador {
            grilla,
            respuestas: &mut self.respuestas,
            colores_tema: self.colores_tema,
            tramo: &mut self.tramo,
            hubo_evento: false,
            recien_borrada: &mut self.recien_borrada,
        };
        self.analizador.advance(&mut manejador, bytes);
        if !manejador.tramo.is_empty() {
            manejador.anotar_evento();
        }
        // Miles de consultas seguidas no son de un programa que espere las respuestas.
        manejador.respuestas.truncate(MAXIMO_RESPUESTAS);
        if manejador.hubo_evento {
            self.pendientes = 0;
        }
        self.pendientes += bytes.len();
        if self.pendientes > MAXIMO_PENDIENTE {
            self.analizador = vte::Parser::new();
            self.pendientes = 0;
        }
    }

    /// El programa borró la pantalla y todavía no escribió nada: lo más probable es que el
    /// contenido nuevo venga en camino.
    pub fn recien_borrada(&self) -> bool {
        self.recien_borrada
    }

    /// Bytes que hay que enviar de vuelta al shell; vacía la lista.
    pub fn tomar_respuestas(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.respuestas)
    }
}

struct Manejador<'a> {
    grilla: &'a mut Grilla,
    respuestas: &'a mut Vec<u8>,
    colores_tema: (Rgb, Rgb),
    /// Texto ASCII seguido que falta escribir en la grilla: de una vez cuesta mucho menos.
    tramo: &'a mut Vec<u8>,
    /// Se completó al menos un carácter o una secuencia.
    hubo_evento: bool,
    recien_borrada: &'a mut bool,
}

/// Lo que codifica un base64 estándar; `None` si no es válido o pasa de 1 MiB.
pub fn bytes_de_base64(datos: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(datos.len() / 4 * 3);
    let (mut acumulado, mut bits) = (0u32, 0u32);
    for &c in datos {
        let valor = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        };
        acumulado = (acumulado << 6) | u32::from(valor);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((acumulado >> bits) as u8);
            acumulado &= (1 << bits) - 1;
        }
        if bytes.len() > 1 << 20 {
            return None;
        }
    }
    Some(bytes)
}

/// Texto UTF-8 de un base64; `None` si no es válido o está vacío.
fn decodificar_base64(datos: &[u8]) -> Option<String> {
    let texto = String::from_utf8_lossy(&bytes_de_base64(datos)?).into_owned();
    (!texto.is_empty()).then_some(texto)
}

/// Ruta que contiene una URL `file://equipo/ruta`, sin codificación de porcentaje.
pub fn ruta_de_url(url: &str) -> Option<String> {
    let resto = url.strip_prefix("file://")?;
    let ruta = &resto[resto.find('/')?..];
    // En Windows llega como `/C:/Users/...`.
    let bytes = ruta.as_bytes();
    let ruta = if bytes.len() > 2 && bytes[2] == b':' {
        &ruta[1..]
    } else {
        ruta
    };
    let mut salida = Vec::new();
    let mut i = 0;
    let origen = ruta.as_bytes();
    while i < origen.len() {
        if origen[i] == b'%'
            && let Some(hex) = ruta.get(i + 1..i + 3)
            && let Ok(valor) = u8::from_str_radix(hex, 16)
        {
            salida.push(valor);
            i += 3;
        } else {
            salida.push(origen[i]);
            i += 1;
        }
    }
    Some(String::from_utf8_lossy(&salida).chars().take(500).collect())
}

/// Primer valor del parámetro `indice`, o `defecto` si falta o es 0.
fn parametro(valores: &[u16], indice: usize, defecto: usize) -> usize {
    match valores.get(indice) {
        Some(&v) if v != 0 => v as usize,
        _ => defecto,
    }
}

impl Manejador<'_> {
    /// Hay que llamarlo antes de atender cualquier cosa que no sea texto sencillo: escribe el que
    /// esté pendiente.
    fn anotar_evento(&mut self) {
        self.hubo_evento = true;
        if !self.tramo.is_empty() {
            self.grilla.poner_tramo(self.tramo);
            self.tramo.clear();
        }
    }
}

impl Perform for Manejador<'_> {
    fn print(&mut self, c: char) {
        *self.recien_borrada = false;
        if let ' '..='~' = c {
            self.tramo.push(c as u8);
        } else {
            self.anotar_evento();
            self.grilla.poner_caracter(c);
        }
    }

    fn execute(&mut self, byte: u8) {
        self.anotar_evento();
        match byte {
            0x07 => self.grilla.campana = true,
            0x0a..=0x0c => self.grilla.salto_linea(),
            0x0d => self.grilla.mover_a_columna(0),
            0x08 => {
                let anterior = self.grilla.cursor.0.saturating_sub(1);
                self.grilla.mover_a_columna(anterior);
            }
            0x09 => {
                // El tabulador se detiene en la última columna, no la sobrepasa.
                let siguiente = (self.grilla.cursor.0 / 8 + 1) * 8;
                self.grilla.mover_a_columna(siguiente);
            }
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], terminado_con_campana: bool) {
        self.anotar_evento();
        // OSC 10 y 11 con «?» preguntan el color de texto y de fondo.
        if let [numero @ (b"10" | b"11"), b"?", ..] = params {
            let (texto, fondo) = self.colores_tema;
            let (r, g, b) = if *numero == b"10" { texto } else { fondo };
            let fin = if terminado_con_campana {
                "\x07"
            } else {
                "\x1b\\"
            };
            let respuesta = format!(
                "\x1b]{};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}{fin}",
                String::from_utf8_lossy(numero)
            );
            self.respuestas.extend_from_slice(respuesta.as_bytes());
            return;
        }
        // OSC 8: hipervínculos (`8;parámetros;dirección`; la dirección puede llevar `;`).
        if let [b"8", _, direccion @ ..] = params {
            let texto = direccion
                .iter()
                .map(|d| String::from_utf8_lossy(d))
                .collect::<Vec<_>>()
                .join(";");
            self.grilla.fijar_enlace(&texto);
            return;
        }
        // OSC 52: un programa pide copiar al portapapeles. Solo se atiende la escritura;
        // la lectura (`?`) nunca se contesta, para que un programa remoto no robe lo copiado.
        if let [b"52", _, datos, ..] = params {
            if *datos != b"?"
                && let Some(texto) = decodificar_base64(datos)
            {
                self.grilla.portapapeles_osc52 = Some(texto);
            }
            return;
        }
        // OSC 133: marcas de prompt (A inicio, B fin del prompt, C inicio de salida, D fin).
        if let [b"133", tipo, resto @ ..] = params {
            match tipo.first() {
                Some(b'A') => self.grilla.marcar_inicio_de_prompt(),
                Some(b'B') => self.grilla.marcar_fin_de_prompt(),
                Some(b'C') => self.grilla.marcar_inicio_de_salida(),
                Some(b'D') => {
                    let codigo = resto
                        .first()
                        .and_then(|c| String::from_utf8_lossy(c).trim().parse().ok());
                    self.grilla.marcar_fin_de_comando(codigo);
                }
                _ => {}
            }
            return;
        }
        // OSC 7 (`file://equipo/ruta`) y OSC 9;9 (`ruta`) anuncian la carpeta actual.
        if let [b"7", url, ..] = params {
            if let Some(ruta) = ruta_de_url(&String::from_utf8_lossy(url)) {
                self.grilla.directorio = ruta;
            }
            return;
        }
        if let [b"9", b"9", ruta, ..] = params {
            let ruta = String::from_utf8_lossy(ruta);
            self.grilla.directorio = ruta.trim_matches('"').chars().take(500).collect();
            return;
        }
        // OSC 9 (`9;mensaje`) y OSC 777 (`777;notify;título;mensaje`) piden avisar al usuario. Con un
        // número detrás, OSC 9 es otra cosa (`9;4` es una barra de progreso).
        let mensaje = match params {
            [b"9", primero, ..] if primero.iter().any(|c| !c.is_ascii_digit()) => &params[1..],
            [b"777", b"notify", resto @ ..] => resto,
            _ => &[],
        };
        if !mensaje.is_empty() {
            let texto = mensaje
                .iter()
                .map(|m| String::from_utf8_lossy(m))
                .collect::<Vec<_>>()
                .join("; ");
            self.grilla.mensaje = Some(texto.chars().take(200).collect());
            return;
        }
        // OSC 0 y 2 fijan el título de la ventana.
        if let [b"0" | b"2", titulo, ..] = params {
            self.grilla.titulo = String::from_utf8_lossy(titulo)
                .chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect();
        }
    }

    fn esc_dispatch(&mut self, intermedios: &[u8], _ignorar: bool, byte: u8) {
        self.anotar_evento();
        if intermedios == b"(" {
            // Juego G0: `0` es el de dibujo de líneas; `B` y los demás, ASCII.
            self.grilla.juego_graficos = byte == b'0';
            return;
        }
        if !intermedios.is_empty() {
            return;
        }
        match byte {
            b'7' => self.grilla.guardar_cursor(),
            b'8' => self.grilla.restaurar_cursor(),
            b'D' => self.grilla.salto_linea(),
            b'E' => {
                self.grilla.mover_a_columna(0);
                self.grilla.salto_linea();
            }
            b'M' => self.grilla.indice_inverso(),
            b'c' => self.grilla.reiniciar(),
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermedios: &[u8], _ignorar: bool, accion: char) {
        self.anotar_evento();
        if intermedios == b"?" {
            self.modo_privado(params, accion);
            return;
        }
        if intermedios == b">" && accion == 'c' {
            // Atributos secundarios: terminal tipo xterm, sin versión.
            self.respuestas.extend_from_slice(b"\x1b[>0;0;0c");
            return;
        }
        if intermedios == b" " && accion == 'q' {
            let forma = params.iter().next().map_or(0, |sub| sub[0]);
            // 0 vuelve a lo configurado; impares parpadean y pares no.
            (self.grilla.forma_cursor_app, self.grilla.parpadeo_app) = match forma {
                1 | 2 => (Some(FormaCursor::Bloque), Some(forma == 1)),
                3 | 4 => (Some(FormaCursor::Subrayado), Some(forma == 3)),
                5 | 6 => (Some(FormaCursor::Barra), Some(forma == 5)),
                _ => (None, None),
            };
            return;
        }
        if !intermedios.is_empty() {
            return;
        }
        if accion == 'm' {
            aplicar_sgr(&mut self.grilla.estilo_actual, params);
            return;
        }

        // Ninguna secuencia de aquí usa más de dos valores.
        let mut valores = [0; 2];
        for (valor, sub) in valores.iter_mut().zip(params.iter()) {
            *valor = sub[0];
        }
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
            'b' => self.grilla.repetir_caracter(n),
            // Tabulador hacia atrás.
            'Z' => {
                let parada = columna.div_ceil(8).saturating_sub(n) * 8;
                self.grilla.mover_a_columna(parada);
            }
            'd' => self.grilla.mover_a(columna, n - 1),
            'H' | 'f' => {
                let nueva_fila = parametro(&valores, 0, 1);
                let nueva_columna = parametro(&valores, 1, 1);
                self.grilla.mover_a(nueva_columna - 1, nueva_fila - 1);
                self.grilla.grabar_al_ir_al_inicio();
            }
            'J' => {
                let modo = valores.first().copied().unwrap_or(0);
                *self.recien_borrada |= modo == 2;
                self.grilla.borrar_pantalla(usize::from(modo));
            }
            'K' => self
                .grilla
                .borrar_en_linea(valores.first().copied().unwrap_or(0) as usize),
            'L' => self.grilla.insertar_lineas(n),
            'M' => self.grilla.eliminar_lineas(n),
            'P' => self.grilla.eliminar_caracteres(n),
            'X' => self.grilla.borrar_caracteres(n),
            '@' => self.grilla.insertar_blancos(n),
            // Sin el límite, unos pocos bytes borrarían el historial y congelarían la ventana.
            'S' => (0..n.min(self.grilla.alto_de_region()))
                .for_each(|_| self.grilla.desplazar_arriba()),
            'T' => {
                (0..n.min(self.grilla.alto_de_region())).for_each(|_| self.grilla.desplazar_abajo())
            }
            'r' => {
                let abajo = parametro(&valores, 1, self.grilla.filas);
                self.grilla
                    .establecer_region(parametro(&valores, 0, 1), abajo);
            }
            // Tamaño del área de texto en caracteres.
            't' if valores.first() == Some(&18) => self.respuestas.extend_from_slice(
                format!("\x1b[8;{};{}t", self.grilla.filas, self.grilla.columnas).as_bytes(),
            ),
            's' => self.grilla.guardar_cursor(),
            'u' => self.grilla.restaurar_cursor(),
            // Estado del dispositivo: «todo en orden».
            'n' if valores.first() == Some(&5) => self.respuestas.extend_from_slice(b"\x1b[0n"),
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
    /// Activar un modo de ratón lo selecciona; desactivarlo solo importa si es el vigente.
    fn fijar_modo_raton(&mut self, modo: ModoRaton, activar: bool) {
        if activar {
            self.grilla.modo_raton = modo;
        } else if self.grilla.modo_raton == modo {
            self.grilla.modo_raton = ModoRaton::Ninguno;
        }
    }

    /// Modos con prefijo `?` (`CSI ? n h` activa y `CSI ? n l` desactiva).
    fn modo_privado(&mut self, params: &Params, accion: char) {
        let activar = match accion {
            'h' => true,
            'l' => false,
            _ => return,
        };
        for sub in params.iter() {
            match sub[0] {
                1 => self.grilla.teclas_cursor_aplicacion = activar,
                7 => self.grilla.autoajuste = activar,
                25 => self.grilla.cursor_visible = activar,
                47 | 1047 | 1049 if activar => self.grilla.entrar_alterna(),
                47 | 1047 | 1049 => self.grilla.salir_alterna(),
                1000 => self.fijar_modo_raton(ModoRaton::Pulsacion, activar),
                1002 => self.fijar_modo_raton(ModoRaton::Arrastre, activar),
                1003 => self.fijar_modo_raton(ModoRaton::Movimiento, activar),
                1004 => self.grilla.reportar_foco = activar,
                1006 => self.grilla.raton_sgr = activar,
                2004 => self.grilla.pegado_con_corchetes = activar,
                _ => {}
            }
        }
    }
}

/// Aplica una secuencia SGR (`CSI ... m`) al estilo con el que se escribe.
fn aplicar_sgr(estilo: &mut Estilo, params: &Params) {
    // El hipervínculo no lo cambia SGR: sigue hasta que el programa lo cierre.
    let enlace = estilo.enlace;
    aplicar_sgr_sin_enlace(estilo, params);
    estilo.enlace = enlace;
}

fn aplicar_sgr_sin_enlace(estilo: &mut Estilo, params: &Params) {
    // `vte` entrega 32 valores como máximo.
    let mut lista: [&[u16]; 32] = [&[]; 32];
    let mut cuantos = 0;
    for (lugar, sub) in lista.iter_mut().zip(params.iter()) {
        *lugar = sub;
        cuantos += 1;
    }
    let lista = &lista[..cuantos];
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
            // Color del subrayado: no se dibuja, pero sus valores no son otros atributos.
            58 => i += leer_color(sub, &lista[i + 1..]).1,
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

    #[test]
    fn desplazar_de_mas_no_borra_el_historial() {
        let mut g = Grilla::nueva(20, 5);
        let mut e = Emulador::nuevo();
        e.procesar(&mut g, "importante\r\n".repeat(50).as_bytes());
        e.procesar(&mut g, &b"\x1b[65535S".repeat(100));
        assert_eq!(g.buscar("importante", false).len(), 50);
    }

    #[test]
    fn una_secuencia_sin_fin_no_crece_sin_limite() {
        let mut g = Grilla::nueva(20, 5);
        let mut e = Emulador::nuevo();
        e.procesar(&mut g, b"\x1b]0;");
        for _ in 0..40 {
            e.procesar(&mut g, &[b'x'; 65_536]);
        }
        // Se abandonó la secuencia: lo siguiente vuelve a ser texto.
        e.procesar(&mut g, b"\x1b[H\x1b[2Jhola");
        assert_eq!(g.buscar("hola", false).len(), 1);
    }

    #[test]
    fn la_pantalla_cuenta_como_recien_borrada_hasta_que_se_escribe() {
        let mut g = Grilla::nueva(20, 5);
        let mut e = escribir(&mut g, "hola");
        assert!(!e.recien_borrada());
        e.procesar(&mut g, b"\x1b[?25l\x1b[2J");
        assert!(e.recien_borrada());
        e.procesar(&mut g, b"\x1b[H\x1b[K");
        assert!(e.recien_borrada());
        e.procesar(&mut g, b"x");
        assert!(!e.recien_borrada());
    }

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
    fn repetir_tabular_atras_y_color_de_subrayado() {
        let mut g = Grilla::nueva(20, 2);
        let mut e = escribir(&mut g, "-\x1b[4b|");
        assert_eq!(fila_como_texto(&g, 0), "-----|");
        e.procesar(&mut g, b"\x1b[1;17H\x1b[Z");
        assert_eq!(g.cursor, (8, 0));
        e.procesar(&mut g, b"\x1b[2Z");
        assert_eq!(g.cursor, (0, 0));
        e.procesar(&mut g, b"\x1b[4;58;5;9mx\x1b[0;58;2;9;9;9;1my");
        assert_eq!(g.celda(0, 0).estilo.atributos, atributo::SUBRAYADO);
        assert_eq!(g.celda(1, 0).estilo.atributos, atributo::NEGRITA);
    }

    #[test]
    fn la_posicion_informada_no_pasa_del_borde() {
        let mut g = Grilla::nueva(10, 2);
        let mut e = escribir(&mut g, "0123456789\x1b[6n");
        assert_eq!(e.tomar_respuestas(), b"\x1b[1;10R");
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

    #[test]
    fn las_marcas_de_prompt_permiten_saltar_y_seleccionar_la_salida() {
        let mut g = Grilla::nueva(20, 4);
        let mut e = Emulador::nuevo();
        // Dos comandos: el primero con salida de dos líneas y éxito, el segundo falla.
        let sesion = "\x1b]133;A\x1b\\$ \x1b]133;B\x1b\\ls\r\n\x1b]133;C\x1b\\uno\r\ndos\r\n\
                      \x1b]133;D;0\x1b\\\x1b]133;A\x1b\\$ \x1b]133;B\x1b\\x\r\n\x1b]133;C\x1b\\error\r\n\
                      \x1b]133;D;1\x1b\\\x1b]133;A\x1b\\$ \x1b]133;B\x1b\\";
        e.procesar(&mut g, sesion.as_bytes());
        assert_eq!(g.marcas.len(), 3);
        assert_eq!(g.marcas[0].codigo, Some(0));
        assert_eq!(g.marcas[1].codigo, Some(1));
        assert!(g.marcas[2].comando.is_some());

        // La última salida con contenido es la de «x»: «error».
        assert!(g.seleccionar_ultima_salida());
        assert_eq!(g.texto_seleccionado().unwrap(), "error");

        // Hacia atrás, el prompt anterior a lo que se ve queda en la primera fila; hacia adelante
        // se vuelve al siguiente.
        g.saltar_marca(false);
        assert_eq!(
            g.lineas_historial() - g.desplazamiento(),
            g.marcas[0].inicio
        );
        g.saltar_marca(true);
        assert_eq!(
            g.desplazamiento(),
            0,
            "el siguiente ya está en la pantalla en vivo"
        );
    }

    #[test]
    fn los_hipervinculos_osc8_marcan_las_celdas_y_sobreviven_a_sgr() {
        let mut g = Grilla::nueva(30, 3);
        escribir(
            &mut g,
            "a\x1b]8;;https://x.com/p;q\x1b\\b\x1b[31mc\x1b[0md\x1b]8;;\x1b\\e",
        );
        let id = |c| g.celda(c, 0).estilo.enlace;
        assert_eq!(id(0), 0);
        assert_ne!(id(1), 0);
        assert_eq!(id(1), id(2));
        assert_eq!(id(1), id(3), "un reinicio de SGR no corta el enlace");
        assert_eq!(id(4), 0, "la secuencia vacía termina el enlace");
        assert_eq!(g.direccion_de_enlace(id(1)), Some("https://x.com/p;q"));
    }

    #[test]
    fn osc9_y_osc777_piden_un_aviso_y_el_progreso_no() {
        let mut g = Grilla::nueva(20, 3);
        let mut e = Emulador::nuevo();
        e.procesar(&mut g, b"\x1b]9;4;1;50\x07\x1b]9;9;\"C:\\\"\x07");
        assert!(g.mensaje.is_none());
        e.procesar(&mut g, "\x1b]9;Terminé\x07".as_bytes());
        assert_eq!(g.mensaje.take().as_deref(), Some("Terminé"));
        e.procesar(&mut g, b"\x1b]777;notify;Codex;listo\x1b\\");
        assert_eq!(g.mensaje.as_deref(), Some("Codex; listo"));
    }

    #[test]
    fn miles_de_consultas_no_acumulan_respuestas() {
        let mut g = Grilla::nueva(30, 3);
        let mut e = Emulador::nuevo();
        e.procesar(&mut g, &b"\x1b[c".repeat(50_000));
        assert_eq!(e.tomar_respuestas().len(), MAXIMO_RESPUESTAS);
    }

    #[test]
    fn osc52_entrega_el_texto_a_copiar_y_no_contesta_consultas() {
        let mut g = Grilla::nueva(30, 3);
        let e = escribir(&mut g, "\x1b]52;c;aG9sYSDDsQ==\x1b\\");
        assert_eq!(g.portapapeles_osc52.as_deref(), Some("hola ñ"));
        assert!(e.respuestas.is_empty());
        g.portapapeles_osc52 = None;
        let e = escribir(&mut g, "\x1b]52;c;?\x1b\\");
        assert!(g.portapapeles_osc52.is_none());
        assert!(e.respuestas.is_empty(), "nunca se revela el portapapeles");
    }

    #[test]
    fn la_marca_se_ve_en_la_linea_del_comando_aunque_el_prompt_ocupe_varias() {
        let mut g = Grilla::nueva(20, 6);
        let mut e = Emulador::nuevo();
        e.procesar(&mut g, b"\x1b]133;A\x1b\\\r\n~\r\n> \x1b]133;B\x1b\\ls");
        let filas: Vec<usize> = g.bloques_visibles().iter().map(|b| b.fila).collect();
        assert_eq!(filas, [2]);
    }

    #[test]
    fn las_marcas_se_ignoran_en_la_pantalla_alterna() {
        let mut g = Grilla::nueva(20, 4);
        let mut e = Emulador::nuevo();
        e.procesar(&mut g, b"\x1b[?1049h\x1b]133;A\x1b\\");
        assert!(g.marcas.is_empty());
    }

    #[test]
    fn la_pantalla_alterna_se_activa_y_se_restaura_con_1049() {
        let mut g = Grilla::nueva(10, 3);
        escribir(&mut g, "prompt");
        escribir(&mut g, "\x1b[?1049h\x1b[Hvim");
        assert!(g.en_alterna());
        assert_eq!(fila_como_texto(&g, 0), "vim");
        escribir(&mut g, "\x1b[?1049l");
        assert!(!g.en_alterna());
        assert_eq!(fila_como_texto(&g, 0), "prompt");
    }

    #[test]
    fn decstbm_define_la_region_y_lleva_el_cursor_al_inicio() {
        let mut g = Grilla::nueva(6, 5);
        escribir(&mut g, "1\r\n2\r\n3\r\n4\r\n5");
        escribir(&mut g, "\x1b[2;4r");
        assert_eq!(g.cursor, (0, 0));
        // Dentro de la región, un salto de línea al pie solo la desplaza a ella.
        escribir(&mut g, "\x1b[4;1H\n");
        assert_eq!(fila_como_texto(&g, 0), "1");
        assert_eq!(fila_como_texto(&g, 1), "3");
        assert_eq!(fila_como_texto(&g, 2), "4");
        assert_eq!(fila_como_texto(&g, 3), "");
        assert_eq!(fila_como_texto(&g, 4), "5");
    }

    #[test]
    fn el_indice_inverso_baja_la_region_al_llegar_arriba() {
        let mut g = Grilla::nueva(6, 3);
        escribir(&mut g, "a\r\nb\r\nc\x1b[H\x1bM");
        assert_eq!(fila_como_texto(&g, 0), "");
        assert_eq!(fila_como_texto(&g, 1), "a");
        assert_eq!(fila_como_texto(&g, 2), "b");
    }

    #[test]
    fn osc_0_y_2_cambian_el_titulo() {
        let mut g = Grilla::nueva(10, 2);
        escribir(&mut g, "\x1b]0;mi shell\x07");
        assert_eq!(g.titulo, "mi shell");
        escribir(&mut g, "\x1b]2;otro\x1b\\");
        assert_eq!(g.titulo, "otro");
    }

    #[test]
    fn los_modos_de_raton_se_activan_y_desactivan() {
        let mut g = Grilla::nueva(10, 2);
        escribir(&mut g, "\x1b[?1000h");
        assert_eq!(g.modo_raton, ModoRaton::Pulsacion);
        escribir(&mut g, "\x1b[?1002h\x1b[?1006h");
        assert_eq!(g.modo_raton, ModoRaton::Arrastre);
        assert!(g.raton_sgr);
        // Desactivar un modo que no es el vigente no cambia nada.
        escribir(&mut g, "\x1b[?1000l");
        assert_eq!(g.modo_raton, ModoRaton::Arrastre);
        escribir(&mut g, "\x1b[?1002l\x1b[?1006l");
        assert_eq!(g.modo_raton, ModoRaton::Ninguno);
        assert!(!g.raton_sgr);
    }

    #[test]
    fn el_juego_de_dibujo_de_lineas_se_activa_con_esc_parentesis_0() {
        let mut g = Grilla::nueva(10, 2);
        escribir(&mut g, "\x1b(0lqk\x1b(Bq");
        assert_eq!(fila_como_texto(&g, 0), "┌─┐q");
    }

    #[test]
    fn el_autoajuste_se_puede_desactivar() {
        let mut g = Grilla::nueva(3, 2);
        escribir(&mut g, "\x1b[?7labcde");
        assert_eq!(fila_como_texto(&g, 0), "abe");
        escribir(&mut g, "\x1b[?7h");
        assert!(g.autoajuste);
    }

    #[test]
    fn responde_al_estado_del_dispositivo() {
        let mut g = Grilla::nueva(10, 2);
        let mut emulador = escribir(&mut g, "\x1b[5n");
        assert_eq!(emulador.tomar_respuestas(), b"\x1b[0n");
    }

    #[test]
    fn el_tabulador_no_pasa_de_la_ultima_columna() {
        let mut g = Grilla::nueva(10, 2);
        escribir(&mut g, "\x1b[1;9H\t");
        assert_eq!(g.cursor, (9, 0));
    }

    #[test]
    fn responde_a_las_consultas_de_terminal() {
        let mut g = Grilla::nueva(80, 24);
        let mut e = escribir(&mut g, "\x1b[>c");
        assert_eq!(e.tomar_respuestas(), b"\x1b[>0;0;0c");
        e.colores_tema = ((1, 2, 3), (255, 0, 16));
        e.procesar(&mut g, b"\x1b]11;?\x07");
        assert_eq!(e.tomar_respuestas(), b"\x1b]11;rgb:ffff/0000/1010\x07");
        e.procesar(&mut g, b"\x1b]10;?\x1b\\");
        assert_eq!(e.tomar_respuestas(), b"\x1b]10;rgb:0101/0202/0303\x1b\\");
        e.procesar(&mut g, b"\x1b[18t");
        assert_eq!(e.tomar_respuestas(), b"\x1b[8;24;80t");
    }

    #[test]
    fn la_forma_del_cursor_y_el_aviso_de_foco_se_configuran() {
        use super::super::grilla::FormaCursor;
        let mut g = Grilla::nueva(10, 2);
        escribir(&mut g, "\x1b[6 q");
        assert_eq!(g.forma_cursor_app, Some(FormaCursor::Barra));
        assert_eq!(g.parpadeo_app, Some(false));
        escribir(&mut g, "\x1b[3 q");
        assert_eq!(g.forma_cursor_app, Some(FormaCursor::Subrayado));
        assert_eq!(g.parpadeo_app, Some(true));
        escribir(&mut g, "\x1b[0 q");
        assert_eq!(g.forma_cursor_app, None);
        escribir(&mut g, "\x1b[?1004h");
        assert!(g.reportar_foco);
        escribir(&mut g, "\x1b[?1004l");
        assert!(!g.reportar_foco);
    }

    #[test]
    fn la_carpeta_actual_se_lee_de_osc_7_y_osc_9_9() {
        let mut g = Grilla::nueva(20, 2);
        escribir(&mut g, "\x1b]7;file://equipo/C:/Mis%20cosas/src\x07");
        assert_eq!(g.directorio, "C:/Mis cosas/src");
        escribir(&mut g, "\x1b]9;9;\"D:\\projects\"\x1b\\");
        assert_eq!(g.directorio, "D:\\projects");
        escribir(&mut g, "\x1b]7;file:///home/piter\x07");
        assert_eq!(g.directorio, "/home/piter");
    }

    #[test]
    fn bel_marca_la_campana_pero_no_el_titulo_osc() {
        let mut g = Grilla::nueva(10, 3);
        escribir(&mut g, "\x1b]0;titulo\x07");
        assert!(!g.campana, "el BEL que cierra un OSC no es una campana");
        escribir(&mut g, "a\x07");
        assert!(g.campana);
    }

    #[test]
    fn emoji_y_cjk_avanzan_dos_columnas() {
        let mut g = Grilla::nueva(10, 2);
        escribir(&mut g, "a漢b");
        assert_eq!(g.cursor, (4, 0));
        assert_eq!(g.celda(3, 0).caracter, 'b');
    }
}

#[cfg(test)]
mod rendimiento {
    use super::*;

    /// Medición manual: `cargo test --release rendimiento -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn procesa_texto_colores_y_redibujos() {
        let linea = "linea de prueba con texto repetido para llenar la terminal 0123456789 abcdefghijklmnopqrstuvwxyz\r\n";
        let colores = "\x1b[32m✔\x1b[0m prueba \x1b[38;5;208mmódulo\x1b[0m::\x1b[1mcaso\x1b[0m … \x1b[2m12 ms\x1b[0m\r\n";
        let redibujo: String = (1..=32)
            .map(|f| format!("\x1b[{f};1H\x1b[2K│ \x1b[36m●\x1b[0m fila {f} de un programa de pantalla completa"))
            .collect();
        for (caso, trozo) in [
            ("texto", linea),
            ("colores", colores),
            ("redibujo", &redibujo),
        ] {
            let datos = trozo.as_bytes().repeat(12_000_000 / trozo.len());
            let mejor = (0..3)
                .map(|_| {
                    let mut grilla = Grilla::nueva(120, 32);
                    let mut emulador = Emulador::nuevo();
                    let inicio = std::time::Instant::now();
                    for trozo in datos.chunks(8192) {
                        emulador.procesar(&mut grilla, trozo);
                    }
                    inicio.elapsed().as_secs_f64()
                })
                .fold(f64::MAX, f64::min);
            println!("{caso}: {:.0} MB/s", datos.len() as f64 / 1e6 / mejor);
        }
    }
}
