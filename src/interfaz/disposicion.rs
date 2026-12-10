//! Reparto de una pestaña en paneles: un árbol de divisiones cuyas hojas son paneles.

use eframe::egui::{Pos2, Rect, Vec2};

/// Separación entre paneles, en píxeles.
pub const SEPARACION: f32 = 4.0;
const PROPORCION_MINIMA: f32 = 0.1;

/// Cómo se reparten los dos lados de una división.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Eje {
    /// Lado a lado: uno a la izquierda y otro a la derecha.
    Horizontal,
    /// Uno arriba y otro abajo.
    Vertical,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direccion {
    Izquierda,
    Derecha,
    Arriba,
    Abajo,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Nodo {
    Hoja(usize),
    Division {
        eje: Eje,
        /// Parte del espacio que ocupa el primer lado (entre 0 y 1).
        proporcion: f32,
        primero: Box<Nodo>,
        segundo: Box<Nodo>,
    },
}

/// Barra entre dos paneles que se puede arrastrar.
pub struct Divisor {
    /// Camino desde la raíz: `false` es el primer lado, `true` el segundo.
    pub ruta: Vec<bool>,
    pub eje: Eje,
    pub zona: Rect,
    /// Espacio total de la división que contiene a esta barra.
    pub contenedor: Rect,
}

impl Nodo {
    /// Identificadores de panel en orden de lectura (izquierda a derecha, arriba a abajo).
    pub fn hojas(&self) -> Vec<usize> {
        match self {
            Nodo::Hoja(id) => vec![*id],
            Nodo::Division {
                primero, segundo, ..
            } => {
                let mut ids = primero.hojas();
                ids.extend(segundo.hojas());
                ids
            }
        }
    }

    /// Divide el panel `objetivo`: queda en el primer lado y `nuevo` ocupa el segundo.
    /// Devuelve `false` si `objetivo` no está en este árbol.
    pub fn dividir(&mut self, objetivo: usize, eje: Eje, nuevo: usize) -> bool {
        match self {
            Nodo::Hoja(id) if *id == objetivo => {
                *self = Nodo::Division {
                    eje,
                    proporcion: 0.5,
                    primero: Box::new(Nodo::Hoja(objetivo)),
                    segundo: Box::new(Nodo::Hoja(nuevo)),
                };
                true
            }
            Nodo::Hoja(_) => false,
            Nodo::Division {
                primero, segundo, ..
            } => primero.dividir(objetivo, eje, nuevo) || segundo.dividir(objetivo, eje, nuevo),
        }
    }

    /// Quita un panel; su hermano ocupa su lugar. Devuelve `None` si era el único
    /// panel del árbol (hay que cerrar la pestaña).
    pub fn quitar(self, objetivo: usize) -> Option<Nodo> {
        match self {
            Nodo::Hoja(id) if id == objetivo => None,
            hoja @ Nodo::Hoja(_) => Some(hoja),
            Nodo::Division {
                eje,
                proporcion,
                primero,
                segundo,
            } => match (primero.quitar(objetivo), segundo.quitar(objetivo)) {
                (Some(a), Some(b)) => Some(Nodo::Division {
                    eje,
                    proporcion,
                    primero: Box::new(a),
                    segundo: Box::new(b),
                }),
                (uno, otro) => uno.or(otro),
            },
        }
    }

    /// Reparte `area` entre los paneles y devuelve cada rectángulo y las barras divisorias.
    pub fn repartir(&self, area: Rect) -> (Vec<(usize, Rect)>, Vec<Divisor>) {
        let (mut paneles, mut divisores) = (Vec::new(), Vec::new());
        self.repartir_en(area, &mut Vec::new(), &mut paneles, &mut divisores);
        (paneles, divisores)
    }

    fn repartir_en(
        &self,
        area: Rect,
        ruta: &mut Vec<bool>,
        paneles: &mut Vec<(usize, Rect)>,
        divisores: &mut Vec<Divisor>,
    ) {
        match self {
            Nodo::Hoja(id) => paneles.push((*id, area)),
            Nodo::Division {
                eje,
                proporcion,
                primero,
                segundo,
            } => {
                let (a, zona, b) = partir(area, *eje, *proporcion);
                divisores.push(Divisor {
                    ruta: ruta.clone(),
                    eje: *eje,
                    zona,
                    contenedor: area,
                });
                ruta.push(false);
                primero.repartir_en(a, ruta, paneles, divisores);
                ruta.pop();
                ruta.push(true);
                segundo.repartir_en(b, ruta, paneles, divisores);
                ruta.pop();
            }
        }
    }

    /// Cambia la proporción de la división a la que lleva `ruta`.
    pub fn fijar_proporcion(&mut self, ruta: &[bool], nueva: f32) {
        if let Nodo::Division {
            proporcion,
            primero,
            segundo,
            ..
        } = self
        {
            match ruta.split_first() {
                None => *proporcion = nueva.clamp(PROPORCION_MINIMA, 1.0 - PROPORCION_MINIMA),
                Some((false, resto)) => primero.fijar_proporcion(resto, nueva),
                Some((true, resto)) => segundo.fijar_proporcion(resto, nueva),
            }
        }
    }
}

/// Parte un rectángulo en dos con una barra en medio: (primero, barra, segundo).
fn partir(area: Rect, eje: Eje, proporcion: f32) -> (Rect, Rect, Rect) {
    match eje {
        Eje::Horizontal => {
            let ancho = (area.width() - SEPARACION).max(0.0);
            let corte = area.min.x + ancho * proporcion;
            (
                Rect::from_min_max(area.min, Pos2::new(corte, area.max.y)),
                Rect::from_min_max(
                    Pos2::new(corte, area.min.y),
                    Pos2::new(corte + SEPARACION, area.max.y),
                ),
                Rect::from_min_max(Pos2::new(corte + SEPARACION, area.min.y), area.max),
            )
        }
        Eje::Vertical => {
            let alto = (area.height() - SEPARACION).max(0.0);
            let corte = area.min.y + alto * proporcion;
            (
                Rect::from_min_max(area.min, Pos2::new(area.max.x, corte)),
                Rect::from_min_max(
                    Pos2::new(area.min.x, corte),
                    Pos2::new(area.max.x, corte + SEPARACION),
                ),
                Rect::from_min_max(Pos2::new(area.min.x, corte + SEPARACION), area.max),
            )
        }
    }
}

/// Proporción que corresponde a arrastrar la barra hasta `puntero`.
pub fn proporcion_para(divisor: &Divisor, puntero: Pos2) -> f32 {
    let c = divisor.contenedor;
    match divisor.eje {
        Eje::Horizontal => (puntero.x - c.min.x - SEPARACION / 2.0) / (c.width() - SEPARACION),
        Eje::Vertical => (puntero.y - c.min.y - SEPARACION / 2.0) / (c.height() - SEPARACION),
    }
}

/// Panel vecino de `actual` en una dirección: el más cercano cuyo centro cae de ese lado.
pub fn vecino(paneles: &[(usize, Rect)], actual: usize, direccion: Direccion) -> Option<usize> {
    let origen = paneles.iter().find(|(id, _)| *id == actual)?.1.center();
    paneles
        .iter()
        .filter(|(id, _)| *id != actual)
        .filter_map(|(id, rect)| {
            let d: Vec2 = rect.center() - origen;
            let (avance, lateral) = match direccion {
                Direccion::Izquierda => (-d.x, d.y.abs()),
                Direccion::Derecha => (d.x, d.y.abs()),
                Direccion::Arriba => (-d.y, d.x.abs()),
                Direccion::Abajo => (d.y, d.x.abs()),
            };
            (avance > 0.0).then_some((*id, avance + lateral * 2.0))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn area() -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::new(1004.0, 504.0))
    }

    #[test]
    fn dividir_deja_el_original_primero_y_el_nuevo_segundo() {
        let mut arbol = Nodo::Hoja(0);
        assert!(arbol.dividir(0, Eje::Horizontal, 1));
        assert!(arbol.dividir(1, Eje::Vertical, 2));
        assert_eq!(arbol.hojas(), [0, 1, 2]);
        assert!(!arbol.dividir(9, Eje::Horizontal, 3));
    }

    #[test]
    fn quitar_un_panel_deja_a_su_hermano_en_su_lugar() {
        let mut arbol = Nodo::Hoja(0);
        arbol.dividir(0, Eje::Horizontal, 1);
        arbol.dividir(1, Eje::Vertical, 2);
        let arbol = arbol.quitar(1).unwrap();
        assert_eq!(arbol.hojas(), [0, 2]);
        let arbol = arbol.quitar(0).unwrap();
        assert_eq!(arbol, Nodo::Hoja(2));
        assert!(arbol.quitar(2).is_none());
    }

    #[test]
    fn repartir_divide_el_espacio_dejando_la_separacion() {
        let mut arbol = Nodo::Hoja(0);
        arbol.dividir(0, Eje::Horizontal, 1);
        let (paneles, divisores) = arbol.repartir(area());
        assert_eq!(paneles[0].1.width(), 500.0);
        assert_eq!(paneles[1].1.width(), 500.0);
        assert_eq!(paneles[1].1.min.x, 504.0);
        assert_eq!(divisores.len(), 1);
        assert_eq!(divisores[0].zona.width(), SEPARACION);
    }

    #[test]
    fn arrastrar_la_barra_cambia_la_proporcion_con_limites() {
        let mut arbol = Nodo::Hoja(0);
        arbol.dividir(0, Eje::Horizontal, 1);
        let (_, divisores) = arbol.repartir(area());
        let nueva = proporcion_para(&divisores[0], Pos2::new(252.0, 10.0));
        assert!((nueva - 0.25).abs() < 0.01);
        arbol.fijar_proporcion(&[], 5.0);
        let (paneles, _) = arbol.repartir(area());
        assert!(paneles[1].1.width() > 90.0);
    }

    #[test]
    fn el_vecino_se_busca_por_direccion() {
        let mut arbol = Nodo::Hoja(0);
        arbol.dividir(0, Eje::Horizontal, 1);
        arbol.dividir(1, Eje::Vertical, 2);
        let (paneles, _) = arbol.repartir(area());
        assert_eq!(vecino(&paneles, 0, Direccion::Derecha), Some(1));
        assert_eq!(vecino(&paneles, 2, Direccion::Arriba), Some(1));
        assert_eq!(vecino(&paneles, 2, Direccion::Izquierda), Some(0));
        assert_eq!(vecino(&paneles, 0, Direccion::Izquierda), None);
    }
}
