//! Color para las palabras que interesan en la salida (errores, avisos, direcciones IP y las que
//! elija el usuario), solo donde el programa no puso ninguno.

use std::borrow::Cow;
use std::net::{Ipv4Addr, Ipv6Addr};

use eframe::egui::Color32;

use super::tema::{self, Paleta};
use crate::configuracion::Resaltado;
use crate::terminal::grilla::{Celda, Color, atributo};

const ERRORES: &[&str] = &[
    "error",
    "errors",
    "errores",
    "err",
    "fail",
    "failed",
    "failure",
    "fallo",
    "falló",
    "fallos",
    "fatal",
    "critical",
    "crítico",
    "exception",
    "excepción",
    "panic",
    "denied",
    "denegado",
    "refused",
    "rechazado",
];
const AVISOS: &[&str] = &[
    "warning",
    "warnings",
    "warn",
    "advertencia",
    "advertencias",
    "deprecated",
    "obsoleto",
    "timeout",
];

pub struct Resaltador {
    /// En minúsculas, con su color. Las primeras mandan.
    palabras: Vec<(Vec<char>, Color)>,
    direcciones: Option<Color>,
}

fn en_minuscula(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn es_de_palabra(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Resaltador {
    /// `None` si no hay nada que resaltar.
    pub fn nuevo(opciones: &Resaltado, paleta: &Paleta) -> Option<Self> {
        if !opciones.activo {
            return None;
        }
        let en_celda = |color: Color32| {
            let c = tema::legible(color, &[paleta.fondo]);
            Color::Rgb(c.r(), c.g(), c.b())
        };
        let mut palabras = Vec::new();
        let mut agregar = |texto: &str, color| {
            let letras: Vec<char> = texto.trim().chars().map(en_minuscula).collect();
            if !letras.is_empty() {
                palabras.push((letras, color));
            }
        };
        for palabra in &opciones.palabras {
            let color = tema::color_de_texto(&palabra.color).unwrap_or(paleta.primario);
            agregar(&palabra.texto, en_celda(color));
        }
        for (activas, lista, color) in [
            (opciones.errores, ERRORES, paleta.peligro),
            (opciones.avisos, AVISOS, paleta.advertencia),
        ] {
            for texto in lista.iter().filter(|_| activas) {
                agregar(texto, en_celda(color));
            }
        }
        let direcciones = opciones.direcciones.then(|| en_celda(paleta.info));
        (!palabras.is_empty() || direcciones.is_some()).then_some(Self {
            palabras,
            direcciones,
        })
    }

    /// Cuánto ocupa y qué color lleva lo que empieza en `i`, que no continúa una palabra.
    fn en(&self, letras: &[char], i: usize) -> Option<(usize, Color)> {
        for (palabra, color) in &self.palabras {
            let fin = i + palabra.len();
            if letras.get(i..fin) == Some(palabra.as_slice())
                && !(es_de_palabra(palabra[palabra.len() - 1])
                    && letras.get(fin).is_some_and(|c| es_de_palabra(*c)))
            {
                return Some((palabra.len(), *color));
            }
        }
        let color = self.direcciones?;
        // Lo que sigue a un punto es parte de un número de versión, por ejemplo.
        let antes = i.checked_sub(1).map_or(' ', |a| letras[a]);
        if antes == '.' || letras[i] == ':' && (es_de_palabra(antes) || antes == ':') {
            return None;
        }
        largo_de_direccion(&letras[i..]).map(|largo| (largo, color))
    }

    pub fn aplicar(&self, celdas: &mut Cow<[Celda]>) {
        let letras: Vec<char> = celdas.iter().map(|c| en_minuscula(c.caracter)).collect();
        let mut i = 0;
        while i < letras.len() {
            if letras[i] == ' ' || i > 0 && es_de_palabra(letras[i - 1]) && es_de_palabra(letras[i])
            {
                i += 1;
                continue;
            }
            let Some((largo, color)) = self.en(&letras, i) else {
                i += 1;
                continue;
            };
            let sin_color = celdas[i..i + largo].iter().all(|c| {
                c.estilo.primer_plano == Color::Predeterminado
                    && c.estilo.fondo == Color::Predeterminado
                    && !c.estilo.tiene(atributo::INVERSO)
            });
            if sin_color {
                for celda in &mut celdas.to_mut()[i..i + largo] {
                    celda.estilo.primer_plano = color;
                }
            }
            i += largo;
        }
    }
}

/// Largo de la dirección IP con la que empieza el texto.
fn largo_de_direccion(letras: &[char]) -> Option<usize> {
    let primera = letras.first()?;
    if !primera.is_ascii_hexdigit() && *primera != ':' {
        return None;
    }
    let tramo = |vale: fn(char) -> bool| -> String {
        let tramo: String = letras.iter().take(46).take_while(|c| vale(**c)).collect();
        // El punto o los dos puntos de la frase no son suyos.
        let sin_final = tramo.trim_end_matches('.');
        match sin_final.strip_suffix(':') {
            Some(resto) if !resto.ends_with(':') => resto.to_owned(),
            _ => sin_final.to_owned(),
        }
    };
    let corta = |largo: usize| !letras.get(largo).is_some_and(|c| es_de_palabra(*c));
    let v4 = tramo(|c| c.is_ascii_digit() || c == '.');
    if v4.parse::<Ipv4Addr>().is_ok() && corta(v4.len()) {
        return Some(v4.len());
    }
    let v6 = tramo(|c| c.is_ascii_hexdigit() || c == ':' || c == '.');
    // `ab::cd` también es un nombre en varios lenguajes: sin cifras no se da por dirección.
    let con_cifras = v6.contains(|c: char| c.is_ascii_digit());
    (con_cifras && v6.parse::<Ipv6Addr>().is_ok() && corta(v6.len())).then_some(v6.len())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::configuracion::Palabra;
    use crate::terminal::grilla::Estilo;

    fn celdas(texto: &str) -> Vec<Celda> {
        let estilo = Estilo::default();
        let caracteres = texto.chars();
        caracteres
            .map(|caracter| Celda { caracter, estilo })
            .collect()
    }

    /// Lo que quedó con color, separado por barras.
    fn resaltado(opciones: &Resaltado, celdas: Vec<Celda>) -> String {
        let paleta = &tema::PALETA_OSCURA;
        let mut fila = Cow::Owned(celdas);
        if let Some(r) = Resaltador::nuevo(opciones, paleta) {
            r.aplicar(&mut fila);
        }
        let partes: Vec<String> = fila
            .chunk_by(|a, b| a.estilo == b.estilo)
            .filter(|t| t[0].estilo.primer_plano != Color::Predeterminado)
            .map(|t| t.iter().map(|c| c.caracter).collect())
            .collect();
        partes.join("|")
    }

    #[test]
    fn resalta_palabras_enteras_y_direcciones_validas() {
        let mut o = Resaltado {
            activo: true,
            ..Resaltado::default()
        };
        let mut casos = vec![
            ("ERROR: no hay errorcode ni terror", "ERROR"),
            ("[warn] algo_error FALLÓ.", "warn|FALLÓ"),
            ("de 10.0.0.1:443 a 192.168.1.20.", "10.0.0.1|192.168.1.20"),
            ("versión 1.2.3 y 1.2.3.4.5 y 999.1.1.1", ""),
            ("fe80::1c2b desde ::1, a las 12:34:56", "fe80::1c2b|::1"),
            ("std::cafe a::b x10.0.0.1 std::1", ""),
            ("ip:10.0.0.1 (10.0.0.2)", "10.0.0.1|10.0.0.2"),
            ("", ""),
        ];
        for (texto, esperado) in casos.drain(..) {
            assert_eq!(resaltado(&o, celdas(texto)), esperado, "{texto}");
        }
        o.palabras = vec![Palabra {
            texto: " Build OK ".into(),
            color: String::new(),
        }];
        o.errores = false;
        assert_eq!(
            resaltado(&o, celdas("build ok, error; build okey")),
            "build ok"
        );
        o.activo = false;
        assert_eq!(resaltado(&o, celdas("build ok")), "");
    }

    #[test]
    fn respeta_los_colores_del_programa() {
        let o = Resaltado {
            activo: true,
            ..Resaltado::default()
        };
        let mut fila = celdas("error error");
        fila[1].estilo.fondo = Color::Indexado(4);
        let mut cow = Cow::Borrowed(fila.as_slice());
        let r = Resaltador::nuevo(&o, &tema::PALETA_OSCURA).unwrap();
        r.aplicar(&mut cow);
        assert!(
            cow[..6]
                .iter()
                .all(|c| c.estilo.primer_plano == Color::Predeterminado)
        );
        assert!(
            cow[6..]
                .iter()
                .all(|c| c.estilo.primer_plano != Color::Predeterminado)
        );
    }
}
