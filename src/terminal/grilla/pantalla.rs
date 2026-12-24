//! Las celdas de la pantalla. Subir una línea es lo que más se repite al volcar texto: en vez de
//! mover todas las filas, la pantalla avanza dentro de un espacio mayor.

use std::ops::{Deref, DerefMut};

use super::Celda;

/// Pantallas que caben en el espacio reservado: solo se mueven las filas cada `RESERVA - 1`.
const RESERVA: usize = 4;

/// Se usa como la lista de sus celdas, fila tras fila.
pub(super) struct Pantalla {
    espacio: Vec<Celda>,
    inicio: usize,
    largo: usize,
}

impl Pantalla {
    /// Sube todo una fila y llena la de abajo con `blanco`.
    pub fn subir(&mut self, columnas: usize, blanco: Celda) {
        let fin = self.inicio + self.largo;
        if fin + columnas <= self.espacio.len() {
            self.inicio += columnas;
        } else if self.largo * RESERVA >= fin + columnas {
            // Todavía no se reservó: una pantalla que nunca sube no ocupa de más.
            self.espacio.resize(self.largo * RESERVA, Celda::VACIA);
            self.inicio += columnas;
        } else {
            self.espacio.copy_within(self.inicio + columnas..fin, 0);
            self.inicio = 0;
        }
        let ultima = self.largo - columnas;
        self[ultima..].fill(blanco);
    }
}

impl From<Vec<Celda>> for Pantalla {
    fn from(celdas: Vec<Celda>) -> Self {
        Self {
            inicio: 0,
            largo: celdas.len(),
            espacio: celdas,
        }
    }
}

impl Deref for Pantalla {
    type Target = [Celda];

    fn deref(&self) -> &[Celda] {
        &self.espacio[self.inicio..self.inicio + self.largo]
    }
}

impl DerefMut for Pantalla {
    fn deref_mut(&mut self) -> &mut [Celda] {
        &mut self.espacio[self.inicio..self.inicio + self.largo]
    }
}
