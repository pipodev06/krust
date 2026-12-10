//! Grilla de celdas: lo que la terminal muestra en pantalla.

/// Color de una celda, resuelto contra la paleta del tema al dibujar.
#[allow(dead_code)] // Tenue y Ansi los usa el parser desde la fase 3.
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

    /// Cambia el tamaño conservando lo que cabe desde la esquina superior izquierda.
    pub fn redimensionar(&mut self, columnas: usize, filas: usize) {
        let mut nueva = Self::nueva(columnas, filas);
        for fila in 0..filas.min(self.filas) {
            for columna in 0..columnas.min(self.columnas) {
                nueva.celdas[fila * columnas + columna] = self.celda(columna, fila);
            }
        }
        nueva.cursor = (
            self.cursor.0.min(columnas.saturating_sub(1)),
            self.cursor.1.min(filas.saturating_sub(1)),
        );
        *self = nueva;
    }

    /// Escribe un carácter en el cursor y lo avanza; al llegar al borde baja de línea.
    pub fn poner_caracter(&mut self, caracter: char) {
        if self.cursor.0 >= self.columnas {
            self.cursor.0 = 0;
            self.salto_linea();
        }
        let indice = self.cursor.1 * self.columnas + self.cursor.0;
        self.celdas[indice] = Celda {
            caracter,
            color: ColorCelda::Texto,
        };
        self.cursor.0 += 1;
    }

    /// Baja el cursor una fila; si estaba en la última, desplaza todo hacia arriba.
    pub fn salto_linea(&mut self) {
        if self.cursor.1 + 1 >= self.filas {
            self.desplazar_arriba();
        } else {
            self.cursor.1 += 1;
        }
    }

    fn desplazar_arriba(&mut self) {
        self.celdas.copy_within(self.columnas.., 0);
        let inicio_ultima = (self.filas - 1) * self.columnas;
        self.celdas[inicio_ultima..].fill(Celda::VACIA);
    }

    /// Mueve el cursor a una posición absoluta, limitada a la grilla.
    pub fn mover_a(&mut self, columna: usize, fila: usize) {
        self.cursor = (
            columna.min(self.columnas.saturating_sub(1)),
            fila.min(self.filas.saturating_sub(1)),
        );
    }

    /// Borra parte de la línea del cursor: 0 hasta el final, 1 desde el inicio, 2 toda.
    pub fn borrar_en_linea(&mut self, modo: usize) {
        let (columna, fila) = self.cursor;
        let base = fila * self.columnas;
        let columna = columna.min(self.columnas.saturating_sub(1));
        let rango = match modo {
            0 => base + columna..base + self.columnas,
            1 => base..base + columna + 1,
            _ => base..base + self.columnas,
        };
        self.celdas[rango].fill(Celda::VACIA);
    }

    /// Borra parte de la pantalla: 0 desde el cursor, 1 hasta el cursor, otro valor toda.
    pub fn borrar_pantalla(&mut self, modo: usize) {
        let (columna, fila) = self.cursor;
        let columna = columna.min(self.columnas.saturating_sub(1));
        let cursor = fila * self.columnas + columna;
        let rango = match modo {
            0 => cursor..self.celdas.len(),
            1 => 0..cursor + 1,
            _ => 0..self.celdas.len(),
        };
        self.celdas[rango].fill(Celda::VACIA);
    }
}
