//! Grilla de celdas: lo que la terminal muestra en pantalla.

/// Color de una celda; se resuelve contra la paleta del tema al dibujar.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Color {
    /// El del tema (texto o fondo, según el caso).
    #[default]
    Predeterminado,
    /// Índice de la paleta de 256 colores (0 a 15 ANSI, 16 a 255 cubo y grises).
    Indexado(u8),
    Rgb(u8, u8, u8),
}

/// Atributos de texto, combinables con `|`.
pub mod atributo {
    pub const NEGRITA: u8 = 1;
    pub const TENUE: u8 = 2;
    pub const CURSIVA: u8 = 4;
    pub const SUBRAYADO: u8 = 8;
    pub const INVERSO: u8 = 16;
    pub const TACHADO: u8 = 32;
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Estilo {
    pub primer_plano: Color,
    pub fondo: Color,
    pub atributos: u8,
}

impl Estilo {
    pub fn tiene(self, atributo: u8) -> bool {
        self.atributos & atributo != 0
    }
}

#[derive(Clone, Copy)]
pub struct Celda {
    pub caracter: char,
    pub estilo: Estilo,
}

impl Celda {
    const VACIA: Celda = Celda {
        caracter: ' ',
        estilo: Estilo {
            primer_plano: Color::Predeterminado,
            fondo: Color::Predeterminado,
            atributos: 0,
        },
    };
}

pub struct Grilla {
    pub columnas: usize,
    pub filas: usize,
    celdas: Vec<Celda>,
    /// Posición del cursor: (columna, fila).
    pub cursor: (usize, usize),
    pub cursor_visible: bool,
    /// Estilo con el que se escribe el texto nuevo (el «lápiz» de SGR).
    pub estilo_actual: Estilo,
    cursor_guardado: (usize, usize),
}

impl Grilla {
    pub fn nueva(columnas: usize, filas: usize) -> Self {
        Self {
            columnas,
            filas,
            celdas: vec![Celda::VACIA; columnas * filas],
            cursor: (0, 0),
            cursor_visible: true,
            estilo_actual: Estilo::default(),
            cursor_guardado: (0, 0),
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
        nueva.cursor_visible = self.cursor_visible;
        nueva.estilo_actual = self.estilo_actual;
        nueva.cursor_guardado = nueva.limitar(self.cursor_guardado);
        *self = nueva;
    }

    fn limitar(&self, (columna, fila): (usize, usize)) -> (usize, usize) {
        (
            columna.min(self.columnas.saturating_sub(1)),
            fila.min(self.filas.saturating_sub(1)),
        )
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
            estilo: self.estilo_actual,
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

    /// Sube el cursor una fila; si estaba en la primera, desplaza todo hacia abajo.
    pub fn indice_inverso(&mut self) {
        if self.cursor.1 == 0 {
            self.desplazar_abajo();
        } else {
            self.cursor.1 -= 1;
        }
    }

    pub fn desplazar_arriba(&mut self) {
        self.celdas.copy_within(self.columnas.., 0);
        let inicio_ultima = (self.filas - 1) * self.columnas;
        self.celdas[inicio_ultima..].fill(Celda::VACIA);
    }

    pub fn desplazar_abajo(&mut self) {
        let total = self.celdas.len();
        self.celdas
            .copy_within(..total - self.columnas, self.columnas);
        self.celdas[..self.columnas].fill(Celda::VACIA);
    }

    /// Mueve el cursor a una posición absoluta, limitada a la grilla.
    pub fn mover_a(&mut self, columna: usize, fila: usize) {
        self.cursor = self.limitar((columna, fila));
    }

    pub fn guardar_cursor(&mut self) {
        self.cursor_guardado = self.cursor;
    }

    pub fn restaurar_cursor(&mut self) {
        self.cursor = self.limitar(self.cursor_guardado);
    }

    /// Borra parte de la línea del cursor: 0 hasta el final, 1 desde el inicio, 2 toda.
    pub fn borrar_en_linea(&mut self, modo: usize) {
        let (columna, fila) = self.limitar(self.cursor);
        let base = fila * self.columnas;
        let rango = match modo {
            0 => base + columna..base + self.columnas,
            1 => base..base + columna + 1,
            _ => base..base + self.columnas,
        };
        self.celdas[rango].fill(Celda::VACIA);
    }

    /// Borra parte de la pantalla: 0 desde el cursor, 1 hasta el cursor, otro valor toda.
    pub fn borrar_pantalla(&mut self, modo: usize) {
        let (columna, fila) = self.limitar(self.cursor);
        let cursor = fila * self.columnas + columna;
        let rango = match modo {
            0 => cursor..self.celdas.len(),
            1 => 0..cursor + 1,
            _ => 0..self.celdas.len(),
        };
        self.celdas[rango].fill(Celda::VACIA);
    }

    /// Inserta `n` líneas en blanco en la fila del cursor; lo de abajo se desplaza.
    pub fn insertar_lineas(&mut self, n: usize) {
        let fila = self.cursor.1;
        let n = n.min(self.filas - fila);
        let inicio = fila * self.columnas;
        let movibles = (self.filas - fila - n) * self.columnas;
        self.celdas
            .copy_within(inicio..inicio + movibles, inicio + n * self.columnas);
        self.celdas[inicio..inicio + n * self.columnas].fill(Celda::VACIA);
    }

    /// Elimina `n` líneas desde la fila del cursor; lo de abajo sube.
    pub fn eliminar_lineas(&mut self, n: usize) {
        let fila = self.cursor.1;
        let n = n.min(self.filas - fila);
        let inicio = fila * self.columnas;
        self.celdas
            .copy_within(inicio + n * self.columnas.., inicio);
        let total = self.celdas.len();
        self.celdas[total - n * self.columnas..].fill(Celda::VACIA);
    }

    /// Borra `n` caracteres desde el cursor sin mover el resto de la línea.
    pub fn borrar_caracteres(&mut self, n: usize) {
        let (columna, fila) = self.limitar(self.cursor);
        let base = fila * self.columnas;
        let fin = (columna + n).min(self.columnas);
        self.celdas[base + columna..base + fin].fill(Celda::VACIA);
    }

    /// Elimina `n` caracteres desde el cursor; el resto de la línea se corre a la izquierda.
    pub fn eliminar_caracteres(&mut self, n: usize) {
        let (columna, fila) = self.limitar(self.cursor);
        let n = n.min(self.columnas - columna);
        let linea = &mut self.celdas[fila * self.columnas..(fila + 1) * self.columnas];
        linea.copy_within(columna + n.., columna);
        linea[self.columnas - n..].fill(Celda::VACIA);
    }

    /// Inserta `n` espacios en el cursor; el resto de la línea se corre a la derecha.
    pub fn insertar_blancos(&mut self, n: usize) {
        let (columna, fila) = self.limitar(self.cursor);
        let n = n.min(self.columnas - columna);
        let linea = &mut self.celdas[fila * self.columnas..(fila + 1) * self.columnas];
        linea.copy_within(columna..self.columnas - n, columna + n);
        linea[columna..columna + n].fill(Celda::VACIA);
    }

    /// Vuelve al estado inicial (`ESC c`).
    pub fn reiniciar(&mut self) {
        self.celdas.fill(Celda::VACIA);
        self.cursor = (0, 0);
        self.cursor_visible = true;
        self.estilo_actual = Estilo::default();
    }
}
