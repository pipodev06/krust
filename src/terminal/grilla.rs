//! Grilla de celdas: lo que la terminal muestra en pantalla.

/// Color de una celda, resuelto contra la paleta del tema al dibujar.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ColorCelda {
    Texto,
    Tenue,
    /// Índice ANSI estándar (0 a 7).
    Ansi(u8),
}

#[derive(Clone, Copy)]
pub struct Celda {
    pub caracter: char,
    pub color: ColorCelda,
}

impl Celda {
    const VACIA: Celda = Celda {
        caracter: ' ',
        color: ColorCelda::Texto,
    };
}

pub struct Grilla {
    pub columnas: usize,
    pub filas: usize,
    celdas: Vec<Celda>,
    /// Posición del cursor: (columna, fila).
    pub cursor: (usize, usize),
}

impl Grilla {
    pub fn nueva(columnas: usize, filas: usize) -> Self {
        Self {
            columnas,
            filas,
            celdas: vec![Celda::VACIA; columnas * filas],
            cursor: (0, 0),
        }
    }

    pub fn celda(&self, columna: usize, fila: usize) -> Celda {
        self.celdas[fila * self.columnas + columna]
    }

    /// Escribe un texto desde (columna, fila); lo que no cabe se descarta.
    pub fn escribir(&mut self, columna: usize, fila: usize, texto: &str, color: ColorCelda) {
        if fila >= self.filas {
            return;
        }
        for (desplazamiento, caracter) in texto.chars().enumerate() {
            let col = columna + desplazamiento;
            if col >= self.columnas {
                break;
            }
            self.celdas[fila * self.columnas + col] = Celda { caracter, color };
        }
    }

    /// Contenido de muestra para la fase 1, hasta que exista el PTY.
    pub fn ejemplo() -> Self {
        use ColorCelda::{Ansi, Tenue, Texto};
        let mut g = Self::nueva(120, 32);
        let ruta = "D:\\projects\\colmena";
        let indicador = |g: &mut Self, fila: usize, orden: &str| {
            g.escribir(0, fila, "PS", Ansi(4));
            g.escribir(3, fila, ruta, Ansi(6));
            g.escribir(3 + ruta.len(), fila, ">", Tenue);
            g.escribir(5 + ruta.len(), fila, orden, Texto);
        };

        indicador(&mut g, 0, "cargo build --release");
        g.escribir(3, 1, "Compiling", Ansi(2));
        g.escribir(13, 1, "eframe v0.38.0", Texto);
        g.escribir(3, 2, "Compiling", Ansi(2));
        g.escribir(13, 2, "colmena v0.1.0 (D:\\projects\\colmena)", Texto);
        g.escribir(4, 3, "Finished", Ansi(2));
        g.escribir(13, 3, "`release` profile [optimized] in 14.2s", Texto);

        indicador(&mut g, 5, "git status --short");
        g.escribir(1, 6, "M", Ansi(3));
        g.escribir(3, 6, "src/interfaz/mod.rs", Texto);
        g.escribir(0, 7, "??", Ansi(1));
        g.escribir(3, 7, "src/interfaz/tema.rs", Texto);

        indicador(&mut g, 9, "ls src");
        g.escribir(
            0,
            10,
            "configuracion  interfaz  pty  terminal  main.rs",
            Ansi(6),
        );

        indicador(&mut g, 12, "");
        g.cursor = (5 + ruta.len(), 12);
        g
    }
}
