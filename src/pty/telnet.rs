//! Protocolo telnet (RFC 854): separa el texto de las órdenes que viajan mezcladas con él y negocia
//! solo lo que una terminal necesita. No hace entrada ni salida.

const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
/// Empieza y termina una subnegociación.
const SB: u8 = 250;
const SE: u8 = 240;
/// Interrumpir el programa remoto.
const IP: u8 = 244;

const ECO: u8 = 1;
/// El servidor no espera su turno para escribir.
const SIN_TURNOS: u8 = 3;
const TIPO_DE_TERMINAL: u8 = 24;
const TAMANO: u8 = 31;

/// Lo que se guarda de una subnegociación, como mucho.
const MAX_SUBNEGOCIACION: usize = 256;

#[derive(Default)]
enum Estado {
    #[default]
    Texto,
    /// Llegó un IAC.
    Orden,
    /// Llegó WILL, WONT, DO o DONT: falta la opción.
    Opcion(u8),
    Subnegociacion(Vec<u8>),
    /// Llegó un IAC dentro de una subnegociación.
    FinDeSubnegociacion(Vec<u8>),
}

/// Lo que resulta de escribir o de recibir.
#[derive(Default, Debug, PartialEq)]
pub struct Resultado {
    /// Para mostrar en la terminal.
    pub texto: Vec<u8>,
    /// Para enviar al servidor.
    pub red: Vec<u8>,
}

pub struct Telnet {
    estado: Estado,
    /// Un retorno de carro llega seguido de un NUL si no va con salto de línea.
    tras_retorno: bool,
    /// Opciones activas del servidor y nuestras.
    suyas: Vec<u8>,
    nuestras: Vec<u8>,
    tamano: (u16, u16),
    /// Línea que se está escribiendo mientras el servidor no se ocupa del eco.
    linea: Vec<u8>,
}

impl Telnet {
    pub fn nuevo(columnas: u16, filas: u16) -> Self {
        Self {
            estado: Estado::Texto,
            tras_retorno: false,
            suyas: Vec::new(),
            nuestras: Vec::new(),
            tamano: (columnas, filas),
            linea: Vec::new(),
        }
    }

    pub fn recibir(&mut self, bytes: &[u8]) -> Resultado {
        let mut r = Resultado::default();
        for &b in bytes {
            self.estado = match std::mem::take(&mut self.estado) {
                Estado::Texto if b == IAC => Estado::Orden,
                Estado::Texto => {
                    self.texto(b, &mut r.texto);
                    Estado::Texto
                }
                Estado::Orden => match b {
                    IAC => {
                        self.texto(IAC, &mut r.texto);
                        Estado::Texto
                    }
                    WILL | WONT | DO | DONT => Estado::Opcion(b),
                    SB => Estado::Subnegociacion(Vec::new()),
                    _ => Estado::Texto,
                },
                Estado::Opcion(orden) => {
                    self.negociar(orden, b, &mut r.red);
                    Estado::Texto
                }
                Estado::Subnegociacion(datos) if b == IAC => Estado::FinDeSubnegociacion(datos),
                Estado::Subnegociacion(mut datos) => {
                    if datos.len() < MAX_SUBNEGOCIACION {
                        datos.push(b);
                    }
                    Estado::Subnegociacion(datos)
                }
                Estado::FinDeSubnegociacion(datos) if b == SE => {
                    const PREGUNTA: u8 = 1;
                    if datos == [TIPO_DE_TERMINAL, PREGUNTA] {
                        r.red.extend([IAC, SB, TIPO_DE_TERMINAL, 0]);
                        r.red.extend(b"xterm-256color");
                        r.red.extend([IAC, SE]);
                    }
                    Estado::Texto
                }
                Estado::FinDeSubnegociacion(datos) => Estado::Subnegociacion(datos),
            };
        }
        r
    }

    fn texto(&mut self, b: u8, texto: &mut Vec<u8>) {
        if !(self.tras_retorno && b == 0) {
            texto.push(b);
        }
        self.tras_retorno = b == b'\r';
    }

    /// Contesta solo a los cambios: contestar también a lo ya acordado no terminaría nunca.
    fn negociar(&mut self, orden: u8, opcion: u8, red: &mut Vec<u8>) {
        let suya = matches!(orden, WILL | WONT);
        let activar = matches!(orden, WILL | DO);
        let (activas, admitidas, si, no): (_, &[u8], _, _) = if suya {
            (&mut self.suyas, &[ECO, SIN_TURNOS], DO, DONT)
        } else {
            let admitidas = &[SIN_TURNOS, TIPO_DE_TERMINAL, TAMANO];
            (&mut self.nuestras, admitidas, WILL, WONT)
        };
        let activa = activas.contains(&opcion);
        if activar == activa {
            return;
        }
        if !activar {
            activas.retain(|o| *o != opcion);
            red.extend([IAC, no, opcion]);
            return;
        }
        if !admitidas.contains(&opcion) {
            red.extend([IAC, no, opcion]);
            return;
        }
        activas.push(opcion);
        red.extend([IAC, si, opcion]);
        if suya && opcion == ECO {
            // Lo escrito hasta ahora lo tiene que ver el servidor, que pasa a encargarse.
            red.append(&mut self.linea);
        } else if !suya && opcion == TAMANO {
            red.extend(self.informe_de_tamano());
        }
    }

    fn informe_de_tamano(&self) -> Vec<u8> {
        let (columnas, filas) = self.tamano;
        let mut informe = vec![IAC, SB, TAMANO];
        for b in [columnas.to_be_bytes(), filas.to_be_bytes()].concat() {
            informe.push(b);
            if b == IAC {
                informe.push(IAC);
            }
        }
        informe.extend([IAC, SE]);
        informe
    }

    /// Anota el tamaño nuevo y devuelve lo que hay que enviar, si el servidor quiere saberlo.
    pub fn redimensionar(&mut self, columnas: u16, filas: u16) -> Vec<u8> {
        self.tamano = (columnas, filas);
        if self.nuestras.contains(&TAMANO) {
            self.informe_de_tamano()
        } else {
            Vec::new()
        }
    }

    /// Prepara lo que se escribió. Si el servidor no se ocupa del eco, la línea se edita aquí y se
    /// envía completa al pulsar Intro.
    pub fn enviar(&mut self, bytes: &[u8]) -> Resultado {
        let mut r = Resultado::default();
        if self.suyas.contains(&ECO) || es_respuesta(bytes) {
            for &b in bytes {
                agregar(b, &mut r.red);
            }
            return r;
        }
        let mut resto = bytes;
        while let [b, siguientes @ ..] = resto {
            resto = siguientes;
            match *b {
                // Las flechas y demás teclas especiales no editan esta línea: enviarlas la
                // estropearía.
                0x1b => resto = tras_la_tecla(resto),
                b'\r' => {
                    r.red.append(&mut self.linea);
                    r.red.extend(b"\r\n");
                    r.texto.extend(b"\r\n");
                }
                0x03 => {
                    self.linea.clear();
                    r.red.extend([IAC, IP]);
                    r.texto.extend(b"^C\r\n");
                }
                0x08 | 0x7f => {
                    // En UTF-8, los bytes 10xxxxxx continúan un carácter: se borra entero.
                    while self.linea.last().is_some_and(|b| b & 0xc0 == 0x80) {
                        self.linea.pop();
                    }
                    if self.linea.pop().is_some() {
                        r.texto.extend(b"\x08 \x08");
                    }
                }
                b if b < 0x20 && b != b'\t' => r.red.push(b),
                b => {
                    agregar(b, &mut self.linea);
                    r.texto.push(b);
                }
            }
        }
        r
    }
}

/// Una línea completa, tal cual y sin eco: así viaja una contraseña que Krust ya tiene.
pub fn linea_directa(texto: &str) -> Vec<u8> {
    let mut red = Vec::new();
    for b in texto.bytes().chain(*b"\r") {
        agregar(b, &mut red);
    }
    red
}

/// Lo que la terminal contesta sola, y no una tecla: posición, identidad, foco o un color.
pub fn es_respuesta(bytes: &[u8]) -> bool {
    match bytes {
        [0x1b, b']' | b'P', _, ..] => true,
        [0x1b, b'[', .., fin] => b"RcnytuIOMm".contains(fin),
        _ => false,
    }
}

/// Lo que sigue a una tecla especial, de la que ya se leyó el ESC.
fn tras_la_tecla(bytes: &[u8]) -> &[u8] {
    match bytes {
        [b'[', resto @ ..] => {
            let fin = resto.iter().position(|b| (0x40..=0x7e).contains(b));
            &resto[fin.map_or(resto.len(), |f| f + 1)..]
        }
        [b'O', _, resto @ ..] => resto,
        // Alt con una letra, o Esc sola.
        [_, resto @ ..] => resto,
        [] => bytes,
    }
}

/// Un IAC que es texto va repetido, y un retorno de carro, con su salto de línea.
fn agregar(b: u8, red: &mut Vec<u8>) {
    red.push(b);
    match b {
        IAC => red.push(IAC),
        b'\r' => red.push(b'\n'),
        _ => {}
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn separa_las_ordenes_del_texto_aunque_lleguen_partidas() {
        let mut t = Telnet::nuevo(80, 24);
        let entero = [
            b'a', IAC, WILL, ECO, b'b', IAC, IAC, IAC, SB, 99, 1, IAC, SE, b'\r', 0, b'c',
        ];
        let mut texto = Vec::new();
        let mut red = Vec::new();
        for b in entero {
            let r = t.recibir(&[b]);
            texto.extend(r.texto);
            red.extend(r.red);
        }
        assert_eq!(texto, [b'a', b'b', IAC, b'\r', b'c']);
        assert_eq!(red, [IAC, DO, ECO]);
    }

    #[test]
    fn acepta_lo_que_conoce_rechaza_lo_demas_y_no_repite_respuestas() {
        let mut t = Telnet::nuevo(255, 24);
        let r = t.recibir(&[IAC, DO, TAMANO, IAC, DO, 39, IAC, WILL, 5]);
        let mut esperado = vec![IAC, WILL, TAMANO];
        // El 255 del tamaño va repetido.
        esperado.extend([IAC, SB, TAMANO, 0, 255, 255, 0, 24, IAC, SE]);
        esperado.extend([IAC, WONT, 39, IAC, DONT, 5]);
        assert_eq!(r.red, esperado);
        assert!(t.recibir(&[IAC, DO, TAMANO]).red.is_empty());
        assert!(!t.redimensionar(100, 30).is_empty());
        assert_eq!(t.recibir(&[IAC, DONT, TAMANO]).red, [IAC, WONT, TAMANO]);
        assert!(t.redimensionar(90, 30).is_empty());
    }

    #[test]
    fn dice_que_terminal_es() {
        let mut t = Telnet::nuevo(80, 24);
        let r = t.recibir(&[IAC, SB, TIPO_DE_TERMINAL, 1, IAC, SE]);
        assert_eq!(&r.red[4..r.red.len() - 2], b"xterm-256color");
    }

    #[test]
    fn sin_eco_del_servidor_la_linea_se_edita_aqui() {
        let mut t = Telnet::nuevo(80, 24);
        let r = t.enviar("añ\u{7f}b".as_bytes());
        assert!(r.red.is_empty());
        assert_eq!(r.texto, "añ\u{8} \u{8}b".as_bytes());
        assert_eq!(t.enviar(b"\r").red, b"ab\r\n");
        // Las flechas y F1 no llegan al servidor en medio de la línea; las respuestas, sí.
        for tecla in ["\x1b[D", "\x1b[1;5C", "\x1b[3~", "\x1bOP", "\x1b"] {
            assert!(t.enviar(tecla.as_bytes()).red.is_empty(), "{tecla:?}");
        }
        assert_eq!(t.enviar(b"\x1b[1;1R").red, b"\x1b[1;1R");
        assert_eq!(t.enviar(b"a\x1b[Hb\r").red, b"ab\r\n");
        // Al encargarse el servidor, recibe lo que estaba a medias y después cada tecla.
        t.enviar(b"x");
        assert_eq!(t.recibir(&[IAC, WILL, ECO]).red, [IAC, DO, ECO, b'x']);
        assert_eq!(t.enviar(b"y\r").red, b"y\r\n");
        assert!(t.enviar(b"z").texto.is_empty());
    }
}
