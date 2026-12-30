//! Lo que sale en la terminal, como texto limpio para guardarlo en un archivo. Una línea se da por
//! terminada al salir de la pantalla: hasta entonces el programa puede reescribirla, como hacen las
//! barras de progreso. Lo que pasa en la pantalla alterna (vim, less) no cuenta.

use super::{CONTINUACION, Celda, Grilla, atributo};

pub(super) struct Grabacion {
    /// Primera línea sin guardar, contando las que el historial ya descartó.
    pub desde: usize,
    /// Celdas de esa línea que ya se guardaron.
    pub saltar: usize,
    texto: String,
    /// Lo último que se guardó porque se borró la pantalla.
    borrado: String,
    /// La pantalla sin guardar cuando el cursor fue al inicio, y la línea en que empezaba.
    al_inicio: Option<(usize, String)>,
}

/// El texto de una fila. La que se partió por el ancho se une con la siguiente.
fn agregar_fila(texto: &mut String, celdas: &[Celda]) {
    let envuelta = celdas
        .last()
        .is_some_and(|c| c.estilo.tiene(atributo::ENVUELTA));
    let desde = texto.len();
    let caracteres = celdas.iter().map(|c| c.caracter);
    texto.extend(caracteres.filter(|c| *c != CONTINUACION));
    if !envuelta {
        let largo = texto[desde..].trim_end().len();
        texto.truncate(desde + largo);
        texto.push('\n');
    }
}

impl Grilla {
    /// Guarda desde la línea del cursor en adelante.
    pub fn empezar_a_grabar(&mut self) {
        let fila = match &self.principal_guardada {
            Some(principal) => principal.cursor.1,
            None => self.cursor.1,
        };
        self.grabacion = Some(Grabacion {
            desde: self.descartadas + self.historial.len() + fila,
            saltar: 0,
            texto: String::new(),
            borrado: String::new(),
            al_inicio: None,
        });
    }

    /// Lo que se terminó de escribir desde la última vez.
    pub fn tomar_grabado(&mut self) -> String {
        self.grabacion
            .as_mut()
            .map(|g| std::mem::take(&mut g.texto))
            .unwrap_or_default()
    }

    /// Deja de guardar. Devuelve lo que faltaba, con lo que hay en la pantalla.
    pub fn terminar_de_grabar(&mut self) -> String {
        let resto = self.pantalla_sin_grabar();
        let texto = self.tomar_grabado();
        self.grabacion = None;
        texto + &resto
    }

    /// Una fila va a pasar al historial.
    pub(super) fn grabar_fila(&mut self, celdas: &[Celda]) {
        let linea = self.descartadas + self.historial.len();
        let Some(g) = &mut self.grabacion else {
            return;
        };
        // Una que volvió del historial al agrandar la ventana ya se guardó.
        if linea >= g.desde {
            let saltar = std::mem::take(&mut g.saltar).min(celdas.len());
            agregar_fila(&mut g.texto, &celdas[saltar..]);
            g.desde = linea + 1;
        }
    }

    /// La pantalla normal desde la primera línea sin guardar hasta la última escrita.
    fn pantalla_sin_grabar(&self) -> String {
        let mut texto = String::new();
        let Some(g) = &self.grabacion else {
            return texto;
        };
        let celdas = match &self.principal_guardada {
            Some(principal) => &principal.celdas,
            None => &self.celdas,
        };
        let primera = g
            .desde
            .saturating_sub(self.descartadas + self.historial.len());
        for (i, fila) in celdas.chunks(self.columnas).enumerate().skip(primera) {
            let saltar = if i == primera { g.saltar } else { 0 };
            agregar_fila(&mut texto, &fila[saltar.min(fila.len())..]);
        }
        let largo = texto.trim_end().len();
        texto.truncate(largo);
        if largo > 0 {
            texto.push('\n');
        }
        texto
    }

    /// Se va a borrar toda la pantalla: lo que había se guarda, y lo que venga empieza arriba.
    pub(super) fn grabar_antes_de_borrar(&mut self) {
        if self.grabacion.is_none() || self.en_alterna() {
            return;
        }
        let pantalla = self.pantalla_sin_grabar();
        self.grabar_borrado(pantalla);
    }

    /// Windows no manda borrar la pantalla con `cls`: va al inicio y vacía las filas una por una.
    /// Aquí se guarda lo que había, y `grabar_si_quedo_vacia` decide si se borró.
    pub fn grabar_al_ir_al_inicio(&mut self) {
        if self.cursor != (0, 0) || self.en_alterna() {
            return;
        }
        let pantalla = self.pantalla_sin_grabar();
        if let Some(g) = &mut self.grabacion {
            g.al_inicio = (!pantalla.is_empty()).then_some((g.desde, pantalla));
        }
    }

    /// Se vació la última fila: si toda la pantalla quedó vacía, cuenta como borrarla.
    pub(super) fn grabar_si_quedo_vacia(&mut self) {
        let Some(g) = &mut self.grabacion else {
            return;
        };
        if g.al_inicio.is_none()
            || self.principal_guardada.is_some()
            || self.celdas.iter().any(|c| c.caracter != ' ')
        {
            return;
        }
        // Si desde entonces salieron líneas por arriba, esas ya se guardaron.
        if let Some((desde, pantalla)) = g.al_inicio.take()
            && desde == g.desde
        {
            self.grabar_borrado(pantalla);
        }
    }

    fn grabar_borrado(&mut self, pantalla: String) {
        let desde = self.descartadas + self.historial.len();
        if let Some(g) = &mut self.grabacion {
            // Un programa que se redibuja entero repetiría lo mismo cada vez.
            if !pantalla.is_empty() && pantalla != g.borrado {
                g.texto.push_str(&pantalla);
                g.borrado = pantalla;
            }
            g.desde = desde;
            g.saltar = 0;
            g.al_inicio = None;
        }
    }

    /// Se vació el historial: las líneas de la pantalla cambian de número.
    pub(super) fn grabar_sin_historial(&mut self, quitadas: usize) {
        if let Some(g) = &mut self.grabacion {
            g.desde = g.desde.saturating_sub(quitadas).max(self.descartadas);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::terminal::parser::Emulador;

    struct Prueba {
        g: Grilla,
        e: Emulador,
        archivo: String,
    }

    impl Prueba {
        fn nueva(columnas: usize, filas: usize, limite: usize) -> Self {
            let mut g = Grilla::con_limite(columnas, filas, limite);
            let mut e = Emulador::nuevo();
            e.procesar(&mut g, b"antes\r\n");
            g.empezar_a_grabar();
            Self {
                g,
                e,
                archivo: String::new(),
            }
        }

        fn sale(&mut self, texto: &str) {
            self.e.procesar(&mut self.g, texto.as_bytes());
            self.archivo += &self.g.tomar_grabado();
        }

        fn fin(mut self) -> String {
            self.archivo += &self.g.terminar_de_grabar();
            assert!(self.g.grabacion.is_none());
            self.archivo
        }
    }

    #[test]
    fn guarda_todo_una_vez_aunque_el_historial_no_alcance() {
        for limite in [0, 2, 1000] {
            let mut p = Prueba::nueva(10, 3, limite);
            let mut esperado = String::new();
            for i in 0..40 {
                p.sale(&format!("\x1b[31mlínea {i}\x1b[0m\r\n"));
                esperado += &format!("línea {i}\n");
            }
            assert_eq!(p.fin(), esperado, "límite {limite}");
        }
    }

    #[test]
    fn une_las_lineas_partidas_y_deja_solo_el_final_de_una_barra_de_progreso() {
        let mut p = Prueba::nueva(10, 4, 100);
        p.sale("abcdefghijklmnopqrstuvwxyz\r\n10 %\r50 %\r100 %\r\n漢字漢字漢字漢字\r\nfin");
        assert_eq!(
            p.fin(),
            "abcdefghijklmnopqrstuvwxyz\n100 %\n漢字漢字漢字漢字\nfin\n"
        );
    }

    #[test]
    fn cambiar_el_tamano_no_repite_ni_pierde_lineas() {
        for reflujo in [true, false] {
            let mut p = Prueba::nueva(20, 6, 1000);
            p.g.reflujo = reflujo;
            let mut esperado = String::new();
            let tamanos = [(20, 3), (20, 9), (12, 4), (31, 7), (9, 2), (20, 6)];
            for (i, (columnas, filas)) in tamanos.into_iter().enumerate() {
                for j in 0..7 {
                    p.sale(&format!("l{i}-{j}\r\n"));
                    esperado += &format!("l{i}-{j}\n");
                }
                p.g.redimensionar(columnas, filas);
            }
            assert_eq!(p.fin(), esperado, "reflujo {reflujo}");
        }
        // Con líneas que se parten de nuevo a la mitad de lo guardado.
        let mut p = Prueba::nueva(10, 3, 1000);
        let larga: String = ('a'..='z').cycle().take(75).collect();
        p.sale(&larga);
        p.g.redimensionar(7, 3);
        p.g.redimensionar(16, 5);
        p.sale("\r\nfin\r\n");
        assert_eq!(p.fin(), format!("{larga}\nfin\n"));
    }

    #[test]
    fn borrar_la_pantalla_no_pierde_lo_que_habia() {
        let mut p = Prueba::nueva(10, 5, 100);
        p.sale("uno\r\ndos\r\n\x1b[H\x1b[2J\x1b[3Jtres\r\n");
        // El mismo dibujo una y otra vez cuenta una sola.
        p.sale("\x1b[H\x1b[Jcuatro\x1b[H\x1b[Jcuatro\x1b[H\x1b[Jcuatro\r\n");
        assert_eq!(p.fin(), "uno\ndos\ntres\ncuatro\ncuatro\n");
    }

    #[test]
    fn el_cls_de_windows_no_pierde_lo_que_habia() {
        let mut p = Prueba::nueva(10, 4, 100);
        p.sale("uno\r\ndos\r\n");
        // Lo que manda la consola de Windows: vacía cada fila, a veces con espacios.
        p.sale("\x1b[H\x1b[K\r\n   \x1b[K\r\n\x1b[K\r\n\x1b[K\x1b[H");
        p.sale("\x1b[3J\x1b[K\r\n\x1b[K\r\n\x1b[K\r\n\x1b[K\x1b[Htres\r\n");
        // Redibujar lo mismo desde el inicio no es borrar.
        p.sale("\x1b[Htres\x1b[K\r\n\x1b[K\r\n\x1b[K\r\n\x1b[K\x1b[2;1Hcuatro");
        assert_eq!(p.fin(), "uno\ndos\ntres\ncuatro\n");
    }

    #[test]
    fn la_pantalla_alterna_no_se_guarda() {
        let mut p = Prueba::nueva(10, 3, 100);
        p.sale("uno\r\n\x1b[?1049hvim\r\n~\r\n~\r\n~\r\n\x1b[2J");
        p.g.redimensionar(12, 4);
        p.sale("más");
        assert_eq!(p.g.tomar_grabado(), "");
        p.sale("\x1b[?1049ldos\r\n");
        assert_eq!(p.fin(), "uno\ndos\n");
    }
}
