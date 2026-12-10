//! Grilla de celdas: lo que la terminal muestra en pantalla.

use std::collections::VecDeque;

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
    /// Líneas que salieron por arriba de la pantalla, de la más antigua a la más reciente.
    historial: VecDeque<Vec<Celda>>,
    limite_historial: usize,
    /// Cuántas líneas hacia atrás está mirando el usuario (0 = pantalla en vivo).
    desplazamiento: usize,
    seleccion: Option<Seleccion>,
    /// Modo 2004: el texto pegado se envuelve entre marcas para que el programa lo distinga.
    pub pegado_con_corchetes: bool,
    /// Modo 1 (DECCKM): las flechas se envían como `ESC O A` en vez de `ESC [ A`.
    pub teclas_cursor_aplicacion: bool,
}

/// Zona seleccionada. Cada punto es (columna, línea absoluta); la línea absoluta
/// cuenta desde la más antigua del historial, así no cambia al llegar salida nueva.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Seleccion {
    ancla: (usize, usize),
    extremo: (usize, usize),
}

/// Líneas de historial que se conservan por defecto.
pub const LIMITE_HISTORIAL: usize = 10_000;

impl Grilla {
    pub fn nueva(columnas: usize, filas: usize) -> Self {
        Self::con_limite(columnas, filas, LIMITE_HISTORIAL)
    }

    pub fn con_limite(columnas: usize, filas: usize, limite_historial: usize) -> Self {
        Self {
            columnas,
            filas,
            celdas: vec![Celda::VACIA; columnas * filas],
            cursor: (0, 0),
            cursor_visible: true,
            estilo_actual: Estilo::default(),
            cursor_guardado: (0, 0),
            historial: VecDeque::new(),
            limite_historial,
            desplazamiento: 0,
            seleccion: None,
            pegado_con_corchetes: false,
            teclas_cursor_aplicacion: false,
        }
    }

    /// Celda de la pantalla en vivo (ignora el desplazamiento).
    pub fn celda(&self, columna: usize, fila: usize) -> Celda {
        self.celdas[fila * self.columnas + columna]
    }

    /// Celda tal como se ve ahora, teniendo en cuenta lo que el usuario retrocedió.
    pub fn celda_visible(&self, columna: usize, fila: usize) -> Celda {
        let global = self.historial.len() - self.desplazamiento + fila;
        if global < self.historial.len() {
            self.historial[global]
                .get(columna)
                .copied()
                .unwrap_or(Celda::VACIA)
        } else {
            self.celda(columna, global - self.historial.len())
        }
    }

    pub fn lineas_historial(&self) -> usize {
        self.historial.len()
    }

    pub fn desplazamiento(&self) -> usize {
        self.desplazamiento
    }

    /// Mueve la vista: positivo hacia el pasado, negativo hacia lo reciente.
    pub fn desplazar_vista(&mut self, lineas: isize) {
        let nuevo = self.desplazamiento as isize + lineas;
        self.desplazamiento = nuevo.clamp(0, self.historial.len() as isize) as usize;
    }

    pub fn ir_al_final(&mut self) {
        self.desplazamiento = 0;
    }

    fn guardar_en_historial(&mut self, linea: Vec<Celda>) {
        if self.limite_historial == 0 {
            return;
        }
        self.historial.push_back(linea);
        if self.historial.len() > self.limite_historial {
            self.historial.pop_front();
            // Todas las líneas absolutas retroceden un lugar.
            if let Some(s) = &mut self.seleccion {
                s.ancla.1 = s.ancla.1.saturating_sub(1);
                s.extremo.1 = s.extremo.1.saturating_sub(1);
            }
        }
    }

    // --- Selección ---

    fn linea_absoluta(&self, fila_visible: usize) -> usize {
        self.historial.len() - self.desplazamiento + fila_visible
    }

    /// Celdas de una línea absoluta (del historial o de la pantalla en vivo).
    fn linea(&self, absoluta: usize) -> Option<&[Celda]> {
        if absoluta < self.historial.len() {
            return Some(&self.historial[absoluta]);
        }
        let fila = absoluta - self.historial.len();
        (fila < self.filas).then(|| &self.celdas[fila * self.columnas..(fila + 1) * self.columnas])
    }

    pub fn hay_seleccion(&self) -> bool {
        self.seleccion.is_some()
    }

    pub fn limpiar_seleccion(&mut self) {
        self.seleccion = None;
    }

    pub fn iniciar_seleccion(&mut self, columna: usize, fila_visible: usize) {
        let punto = (columna, self.linea_absoluta(fila_visible));
        self.seleccion = Some(Seleccion {
            ancla: punto,
            extremo: punto,
        });
    }

    pub fn extender_seleccion(&mut self, columna: usize, fila_visible: usize) {
        let punto = (columna, self.linea_absoluta(fila_visible));
        if let Some(s) = &mut self.seleccion {
            s.extremo = punto;
        }
    }

    /// Selecciona la palabra bajo la celda (doble clic).
    pub fn seleccionar_palabra(&mut self, columna: usize, fila_visible: usize) {
        fn es_de_palabra(c: char) -> bool {
            c.is_alphanumeric() || "_-./\\:~@%+=".contains(c)
        }
        let absoluta = self.linea_absoluta(fila_visible);
        let Some(linea) = self.linea(absoluta) else {
            return;
        };
        let columna = columna.min(linea.len().saturating_sub(1));
        let (mut izquierda, mut derecha) = (columna, columna);
        if es_de_palabra(linea[columna].caracter) {
            while izquierda > 0 && es_de_palabra(linea[izquierda - 1].caracter) {
                izquierda -= 1;
            }
            while derecha + 1 < linea.len() && es_de_palabra(linea[derecha + 1].caracter) {
                derecha += 1;
            }
        }
        self.seleccion = Some(Seleccion {
            ancla: (izquierda, absoluta),
            extremo: (derecha, absoluta),
        });
    }

    /// Selecciona la línea completa (triple clic).
    pub fn seleccionar_linea(&mut self, fila_visible: usize) {
        let absoluta = self.linea_absoluta(fila_visible);
        self.seleccion = Some(Seleccion {
            ancla: (0, absoluta),
            extremo: (self.columnas.saturating_sub(1), absoluta),
        });
    }

    /// Extremos de la selección en orden de lectura: ((columna, línea), (columna, línea)).
    fn rango_seleccion(&self) -> Option<((usize, usize), (usize, usize))> {
        let s = self.seleccion?;
        let (a, b) = (s.ancla, s.extremo);
        // Se compara primero la línea y luego la columna.
        Some(if (a.1, a.0) <= (b.1, b.0) {
            (a, b)
        } else {
            (b, a)
        })
    }

    pub fn esta_seleccionada(&self, columna: usize, fila_visible: usize) -> bool {
        let Some(((c0, l0), (c1, l1))) = self.rango_seleccion() else {
            return false;
        };
        let linea = self.linea_absoluta(fila_visible);
        (l0..=l1).contains(&linea) && (linea > l0 || columna >= c0) && (linea < l1 || columna <= c1)
    }

    /// Texto de la selección, sin espacios sobrantes al final de cada línea.
    pub fn texto_seleccionado(&self) -> Option<String> {
        let ((c0, l0), (c1, l1)) = self.rango_seleccion()?;
        let mut lineas = Vec::new();
        for absoluta in l0..=l1 {
            let celdas = self.linea(absoluta).unwrap_or(&[]);
            let desde = if absoluta == l0 { c0 } else { 0 };
            let hasta = if absoluta == l1 { c1 + 1 } else { celdas.len() };
            let hasta = hasta.min(celdas.len());
            let texto: String = celdas
                .get(desde..hasta)
                .unwrap_or(&[])
                .iter()
                .map(|celda| celda.caracter)
                .collect();
            lineas.push(texto.trim_end().to_owned());
        }
        let texto = lineas.join("\n");
        (!texto.is_empty()).then_some(texto)
    }

    /// Cambia el tamaño. Al achicar la altura, lo que sobra arriba pasa al historial;
    /// al agrandarla, se recuperan líneas del historial. El ancho recorta o rellena
    /// cada línea (no hay reflujo de líneas largas).
    pub fn redimensionar(&mut self, columnas: usize, filas: usize) {
        let mut lineas: Vec<Vec<Celda>> = self
            .celdas
            .chunks(self.columnas)
            .map(<[Celda]>::to_vec)
            .collect();
        let mut fila_cursor = self.cursor.1;

        if filas < lineas.len() {
            let exceso = lineas.len() - filas;
            // Primero se descartan filas vacías bajo el cursor; el resto sube al historial.
            let debajo = lineas.len() - 1 - fila_cursor;
            let quitar_abajo = exceso.min(debajo);
            lineas.truncate(lineas.len() - quitar_abajo);
            let quitar_arriba = exceso - quitar_abajo;
            let salientes: Vec<Vec<Celda>> = lineas.drain(..quitar_arriba).collect();
            for linea in salientes {
                self.guardar_en_historial(linea);
            }
            fila_cursor -= quitar_arriba;
        } else {
            while lineas.len() < filas {
                match self.historial.pop_back() {
                    Some(linea) => {
                        lineas.insert(0, linea);
                        fila_cursor += 1;
                    }
                    None => lineas.push(Vec::new()),
                }
            }
        }

        for linea in &mut lineas {
            linea.resize(columnas, Celda::VACIA);
        }
        self.celdas = lineas.concat();
        self.columnas = columnas;
        self.filas = filas;
        self.cursor = (
            self.cursor.0.min(columnas.saturating_sub(1)),
            fila_cursor.min(filas.saturating_sub(1)),
        );
        self.cursor_guardado = self.limitar(self.cursor_guardado);
        self.desplazamiento = self.desplazamiento.min(self.historial.len());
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

    /// Sube todo una línea; la primera pasa al historial. Si el usuario estaba
    /// mirando el pasado, su vista se queda en el mismo texto.
    pub fn desplazar_arriba(&mut self) {
        let primera = self.celdas[..self.columnas].to_vec();
        self.guardar_en_historial(primera);
        if self.desplazamiento > 0 {
            self.desplazamiento = (self.desplazamiento + 1).min(self.historial.len());
        }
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
        self.seleccion = None;
        self.pegado_con_corchetes = false;
        self.teclas_cursor_aplicacion = false;
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn escribir(grilla: &mut Grilla, texto: &str) {
        for c in texto.chars() {
            match c {
                '\n' => {
                    grilla.cursor.0 = 0;
                    grilla.salto_linea();
                }
                c => grilla.poner_caracter(c),
            }
        }
    }

    fn texto_fila(grilla: &Grilla, fila: usize) -> String {
        (0..grilla.columnas)
            .map(|c| grilla.celda_visible(c, fila).caracter)
            .collect::<String>()
            .trim_end()
            .to_owned()
    }

    #[test]
    fn las_lineas_que_salen_van_al_historial() {
        let mut g = Grilla::nueva(5, 2);
        escribir(&mut g, "a\nb\nc\nd");
        assert_eq!(g.lineas_historial(), 2);
        assert_eq!(texto_fila(&g, 0), "c");
        g.desplazar_vista(2);
        assert_eq!(texto_fila(&g, 0), "a");
        assert_eq!(texto_fila(&g, 1), "b");
    }

    #[test]
    fn el_desplazamiento_se_limita_al_historial() {
        let mut g = Grilla::nueva(5, 2);
        escribir(&mut g, "a\nb\nc");
        g.desplazar_vista(100);
        assert_eq!(g.desplazamiento(), 1);
        g.desplazar_vista(-100);
        assert_eq!(g.desplazamiento(), 0);
    }

    #[test]
    fn la_vista_retrocedida_no_se_mueve_cuando_llega_salida_nueva() {
        let mut g = Grilla::nueva(5, 2);
        escribir(&mut g, "a\nb\nc");
        g.desplazar_vista(1);
        assert_eq!(texto_fila(&g, 0), "a");
        escribir(&mut g, "\nd\ne");
        assert_eq!(texto_fila(&g, 0), "a");
    }

    #[test]
    fn el_historial_respeta_su_limite() {
        let mut g = Grilla::con_limite(5, 2, 3);
        escribir(&mut g, "1\n2\n3\n4\n5\n6\n7");
        assert_eq!(g.lineas_historial(), 3);
        g.desplazar_vista(3);
        assert_eq!(texto_fila(&g, 0), "3");
    }

    #[test]
    fn al_achicar_la_altura_lo_de_arriba_pasa_al_historial() {
        let mut g = Grilla::nueva(5, 4);
        escribir(&mut g, "a\nb\nc\nd");
        g.redimensionar(5, 2);
        assert_eq!(texto_fila(&g, 0), "c");
        assert_eq!(texto_fila(&g, 1), "d");
        assert_eq!(g.cursor.1, 1);
        assert_eq!(g.lineas_historial(), 2);
    }

    #[test]
    fn al_achicar_se_descartan_primero_las_filas_vacias_bajo_el_cursor() {
        let mut g = Grilla::nueva(5, 5);
        escribir(&mut g, "a\nb");
        g.redimensionar(5, 3);
        assert_eq!(g.lineas_historial(), 0);
        assert_eq!(texto_fila(&g, 0), "a");
        assert_eq!(texto_fila(&g, 1), "b");
    }

    #[test]
    fn al_agrandar_se_recuperan_lineas_del_historial() {
        let mut g = Grilla::nueva(5, 2);
        escribir(&mut g, "a\nb\nc\nd");
        g.redimensionar(5, 4);
        assert_eq!(g.lineas_historial(), 0);
        assert_eq!(texto_fila(&g, 0), "a");
        assert_eq!(texto_fila(&g, 3), "d");
        assert_eq!(g.cursor.1, 3);
    }

    #[test]
    fn al_cambiar_el_ancho_se_recorta_o_se_rellena() {
        let mut g = Grilla::nueva(6, 2);
        escribir(&mut g, "abcdef");
        g.redimensionar(3, 2);
        assert_eq!(texto_fila(&g, 0), "abc");
        g.redimensionar(8, 2);
        assert_eq!(texto_fila(&g, 0), "abc");
        assert_eq!(g.columnas, 8);
    }

    #[test]
    fn la_seleccion_copia_el_texto_en_orden_de_lectura() {
        let mut g = Grilla::nueva(12, 3);
        escribir(&mut g, "hola mundo\nsegunda\ntercera");
        // Se arrastra de atrás hacia adelante: el orden de los extremos no importa.
        g.iniciar_seleccion(2, 2);
        g.extender_seleccion(5, 0);
        assert_eq!(
            g.texto_seleccionado().as_deref(),
            Some("mundo\nsegunda\nter")
        );
    }

    #[test]
    fn doble_clic_selecciona_la_palabra_y_triple_la_linea() {
        let mut g = Grilla::nueva(21, 2);
        escribir(&mut g, "cargo build --release");
        g.seleccionar_palabra(7, 0);
        assert_eq!(g.texto_seleccionado().as_deref(), Some("build"));
        g.seleccionar_linea(0);
        assert_eq!(
            g.texto_seleccionado().as_deref(),
            Some("cargo build --release")
        );
    }

    #[test]
    fn la_seleccion_sigue_al_mismo_texto_cuando_sube_la_pantalla() {
        let mut g = Grilla::nueva(6, 2);
        escribir(&mut g, "uno\ndos");
        g.iniciar_seleccion(0, 1);
        g.extender_seleccion(2, 1);
        escribir(&mut g, "\ntres\ncuatro");
        assert_eq!(g.texto_seleccionado().as_deref(), Some("dos"));
        assert!(!g.esta_seleccionada(0, 1));
    }

    #[test]
    fn la_seleccion_se_marca_celda_por_celda() {
        let mut g = Grilla::nueva(6, 2);
        escribir(&mut g, "abcdef");
        g.iniciar_seleccion(1, 0);
        g.extender_seleccion(3, 0);
        let marcadas: Vec<bool> = (0..6).map(|c| g.esta_seleccionada(c, 0)).collect();
        assert_eq!(marcadas, [false, true, true, true, false, false]);
    }
}
