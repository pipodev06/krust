//! Codificación de los eventos de ratón que se envían a programas que los piden
//! (`vim`, `htop`, `less` con ratón, etc.).

/// Botón o rueda del evento.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Boton {
    Izquierdo,
    Medio,
    Derecho,
    /// Movimiento sin botón pulsado.
    Ninguno,
    RuedaArriba,
    RuedaAbajo,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Accion {
    Pulsar,
    Soltar,
    Mover,
}

#[derive(Clone, Copy, Default)]
pub struct Teclas {
    pub mayus: bool,
    pub alt: bool,
    pub ctrl: bool,
}

pub struct EventoRaton {
    pub boton: Boton,
    pub accion: Accion,
    /// Celda, contando desde 0.
    pub columna: usize,
    pub fila: usize,
    pub teclas: Teclas,
}

/// Bytes del evento, o `None` si no se puede expresar (el formato clásico solo
/// llega hasta la celda 223).
pub fn codificar(evento: &EventoRaton, sgr: bool) -> Option<Vec<u8>> {
    let base: usize = match evento.boton {
        Boton::Izquierdo => 0,
        Boton::Medio => 1,
        Boton::Derecho => 2,
        Boton::Ninguno => 3,
        Boton::RuedaArriba => 64,
        Boton::RuedaAbajo => 65,
    };
    let teclas = evento.teclas;
    let modificadores =
        4 * usize::from(teclas.mayus) + 8 * usize::from(teclas.alt) + 16 * usize::from(teclas.ctrl);
    let movimiento = if evento.accion == Accion::Mover {
        32
    } else {
        0
    };

    if sgr {
        let codigo = base + modificadores + movimiento;
        let final_ = if evento.accion == Accion::Soltar {
            'm'
        } else {
            'M'
        };
        return Some(
            format!(
                "\x1b[<{codigo};{};{}{final_}",
                evento.columna + 1,
                evento.fila + 1
            )
            .into_bytes(),
        );
    }

    // Formato clásico: al soltar no se informa qué botón era.
    let base = if evento.accion == Accion::Soltar {
        3
    } else {
        base
    };
    let codigo = base + modificadores + movimiento + 32;
    let columna = evento.columna + 33;
    let fila = evento.fila + 33;
    if codigo > 255 || columna > 255 || fila > 255 {
        return None;
    }
    Some(vec![
        0x1b,
        b'[',
        b'M',
        codigo as u8,
        columna as u8,
        fila as u8,
    ])
}

/// Ningún botón del ratón está pulsado de verdad, diga lo que diga la última noticia del sistema.
#[cfg(windows)]
pub fn ningun_boton_pulsado() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(tecla: i32) -> i16;
    }
    // Los dos, porque se pueden intercambiar para zurdos.
    // SAFETY: solo consulta el estado de una tecla; no recibe punteros.
    [1, 2]
        .into_iter()
        .all(|boton| unsafe { GetAsyncKeyState(boton) } >= 0)
}

/// En los demás sistemas no se puede saber.
#[cfg(not(windows))]
pub fn ningun_boton_pulsado() -> bool {
    false
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn evento(boton: Boton, accion: Accion, columna: usize, fila: usize) -> EventoRaton {
        EventoRaton {
            boton,
            accion,
            columna,
            fila,
            teclas: Teclas::default(),
        }
    }

    #[test]
    fn pulsar_y_soltar_en_formato_sgr() {
        let pulsar = evento(Boton::Izquierdo, Accion::Pulsar, 9, 4);
        assert_eq!(codificar(&pulsar, true).unwrap(), b"\x1b[<0;10;5M");
        let soltar = evento(Boton::Izquierdo, Accion::Soltar, 9, 4);
        assert_eq!(codificar(&soltar, true).unwrap(), b"\x1b[<0;10;5m");
    }

    #[test]
    fn rueda_y_modificadores_en_formato_sgr() {
        let mut arriba = evento(Boton::RuedaArriba, Accion::Pulsar, 0, 0);
        assert_eq!(codificar(&arriba, true).unwrap(), b"\x1b[<64;1;1M");
        arriba.teclas.ctrl = true;
        assert_eq!(codificar(&arriba, true).unwrap(), b"\x1b[<80;1;1M");
    }

    #[test]
    fn el_movimiento_suma_32() {
        let arrastre = evento(Boton::Izquierdo, Accion::Mover, 1, 1);
        assert_eq!(codificar(&arrastre, true).unwrap(), b"\x1b[<32;2;2M");
        let sin_boton = evento(Boton::Ninguno, Accion::Mover, 1, 1);
        assert_eq!(codificar(&sin_boton, true).unwrap(), b"\x1b[<35;2;2M");
    }

    #[test]
    fn formato_clasico_y_su_limite() {
        let pulsar = evento(Boton::Izquierdo, Accion::Pulsar, 0, 0);
        assert_eq!(codificar(&pulsar, false).unwrap(), b"\x1b[M !!");
        let soltar = evento(Boton::Izquierdo, Accion::Soltar, 0, 0);
        assert_eq!(codificar(&soltar, false).unwrap(), b"\x1b[M#!!");
        let lejos = evento(Boton::Izquierdo, Accion::Pulsar, 300, 0);
        assert!(codificar(&lejos, false).is_none());
        assert!(codificar(&lejos, true).is_some());
    }
}
