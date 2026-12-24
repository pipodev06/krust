//! Una línea del historial. Guardar sus celdas costaría 16 bytes por carácter, y un panel guarda
//! miles de líneas: se guarda su texto y dónde cambia el estilo.

use super::{Celda, Estilo, atributo};

#[derive(Default)]
pub(super) struct LineaGuardada {
    texto: Box<str>,
    /// Celda en la que termina cada estilo. Vacío si toda la línea lleva el predeterminado.
    tramos: Box<[(u32, Estilo)]>,
}

impl LineaGuardada {
    /// Las celdas vacías del final no se guardan.
    pub fn nueva(celdas: &[Celda]) -> Self {
        let normal = Estilo::default();
        let largo = celdas
            .iter()
            .rposition(|c| c.caracter != ' ' || c.estilo != normal)
            .map_or(0, |ultima| ultima + 1);
        let celdas = &celdas[..largo];
        let mut tramos = Vec::new();
        for (i, tramo) in celdas.chunk_by(|a, b| a.estilo == b.estilo).enumerate() {
            let fin = tramos.last().map_or(0, |(fin, _)| *fin) + tramo.len() as u32;
            if i > 0 || tramo.len() < largo || tramo[0].estilo != normal {
                tramos.push((fin, tramo[0].estilo));
            }
        }
        let mut texto = String::with_capacity(largo);
        texto.extend(celdas.iter().map(|c| c.caracter));
        Self {
            texto: texto.into(),
            tramos: tramos.into(),
        }
    }

    pub fn celdas(&self) -> Vec<Celda> {
        let mut tramos = self.tramos.iter();
        let mut actual = tramos.next();
        let mut celdas = Vec::with_capacity(self.texto.len());
        for (i, caracter) in self.texto.chars().enumerate() {
            while actual.is_some_and(|(fin, _)| *fin as usize <= i) {
                actual = tramos.next();
            }
            let estilo = actual.map_or_else(Estilo::default, |(_, estilo)| *estilo);
            celdas.push(Celda { caracter, estilo });
        }
        celdas
    }

    pub fn estilos(&self) -> impl Iterator<Item = Estilo> + '_ {
        self.tramos.iter().map(|(_, estilo)| *estilo)
    }

    /// La línea sigue en la de abajo.
    pub fn envuelta(&self) -> bool {
        let ultimo = self.tramos.last();
        ultimo.is_some_and(|(_, estilo)| estilo.tiene(atributo::ENVUELTA))
    }
}

#[cfg(test)]
mod pruebas {
    use super::super::{CONTINUACION, Color};
    use super::*;

    #[test]
    fn una_linea_se_recupera_igual_salvo_lo_vacio_del_final() {
        let rojo = Estilo {
            primer_plano: Color::Indexado(1),
            enlace: 3,
            ..Default::default()
        };
        let fondo = Estilo {
            fondo: Color::Rgb(1, 2, 3),
            atributos: atributo::ENVUELTA,
            ..Default::default()
        };
        let normal = Estilo::default();
        let casos: [&[(char, Estilo)]; 6] = [
            &[],
            &[('a', normal), (' ', normal)],
            &[('a', rojo), ('b', rojo)],
            &[
                ('a', normal),
                ('日', rojo),
                (CONTINUACION, rojo),
                ('ñ', normal),
            ],
            &[(' ', normal), (' ', fondo)],
            &[('a', rojo), ('b', normal), (' ', normal)],
        ];
        for caso in casos {
            let celda = |&(caracter, estilo)| Celda { caracter, estilo };
            let guardada = LineaGuardada::nueva(&caso.iter().map(celda).collect::<Vec<_>>());
            let mut leida: Vec<_> = (guardada.celdas().iter())
                .map(|c| (c.caracter, c.estilo))
                .collect();
            assert_ne!(leida.last(), Some(&(' ', normal)));
            leida.resize(caso.len(), (' ', normal));
            assert_eq!(leida, caso);
            let ultimo = caso.last().is_some_and(|c| c.1.tiene(atributo::ENVUELTA));
            assert_eq!(guardada.envuelta(), ultimo);
        }
    }
}
