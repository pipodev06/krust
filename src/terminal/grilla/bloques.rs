//! Bloques de comandos: lo que el shell anuncia con OSC 133 (dónde empieza cada prompt, su comando y
//! su salida) y las salidas plegadas.
//!
//! Las marcas y los pliegues guardan líneas «eternas»: cuentan también las que el historial ya
//! descartó, así no hay que corregirlas cada vez que se descarta una.

use std::ops::Range;
use std::time::{Duration, Instant};

use super::{CONTINUACION, Celda, Grilla, Seleccion};

/// Marcas que se conservan, como mucho.
const MAX_MARCAS: usize = 5000;

/// Un comando según las marcas del shell. Todas las posiciones son líneas eternas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marca {
    /// Línea donde empieza el prompt.
    pub inicio: usize,
    /// Línea donde termina el prompt y se escribe el comando.
    pub comando: Option<usize>,
    /// Columna en la que empieza el comando.
    columna: usize,
    /// Línea donde empieza la salida, si el shell la anuncia.
    salida: Option<usize>,
    /// Código de salida del comando, cuando terminó y el shell lo informa.
    pub codigo: Option<i32>,
    empezo: Option<Instant>,
    /// Lo que tardó, si el shell anuncia cuándo empieza y cuándo termina.
    duracion: Option<Duration>,
}

impl Marca {
    fn nueva(inicio: usize) -> Self {
        Self {
            inicio,
            comando: None,
            columna: 0,
            salida: None,
            codigo: None,
            empezo: None,
            duracion: None,
        }
    }

    /// Línea en la que se ve el comando. Hay shells que no anuncian dónde se escribe.
    fn fila_del_comando(&self) -> usize {
        self.comando.unwrap_or(self.inicio)
    }
}

/// Un comando que está a la vista.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bloque {
    /// Posición en la lista de marcas.
    pub indice: usize,
    /// Fila de la pantalla donde se escribió el comando.
    pub fila: usize,
    pub codigo: Option<i32>,
    pub duracion: Option<Duration>,
    /// Líneas de salida que están plegadas.
    pub plegadas: Option<usize>,
}

impl Grilla {
    fn linea_eterna_del_cursor(&self) -> usize {
        self.descartadas + self.historial.len() + self.cursor.1
    }

    /// `A`: empieza un prompt.
    pub fn marcar_inicio_de_prompt(&mut self) {
        if self.en_alterna() {
            return;
        }
        let inicio = self.linea_eterna_del_cursor();
        // Las marcas de aquí en adelante son de algo que se borró: el prompt nuevo está en su lugar.
        let vigentes = self.descartadas..inicio;
        self.marcas.retain(|m| vigentes.contains(&m.inicio));
        self.pliegues
            .retain(|p| p.end > vigentes.start && p.end <= inicio);
        if self.marcas.len() >= MAX_MARCAS {
            self.marcas.remove(0);
        }
        self.marcas.push(Marca::nueva(inicio));
    }

    /// La marca del comando en curso, salvo en la pantalla alterna.
    fn marca_actual(&mut self) -> Option<&mut Marca> {
        if self.en_alterna() {
            None
        } else {
            self.marcas.last_mut()
        }
    }

    /// `B`: termina el prompt; lo que sigue lo escribe el usuario.
    pub fn marcar_fin_de_prompt(&mut self) {
        let (linea, columna) = (self.linea_eterna_del_cursor(), self.cursor.0);
        if let Some(m) = self.marca_actual()
            && m.comando.is_none()
            // Un programa puede mover el cursor antes de anunciarlo; más arriba no hay prompt.
            && linea >= m.inicio
        {
            m.comando = Some(linea);
            m.columna = columna;
        }
    }

    /// `C`: empieza la salida del comando.
    pub fn marcar_inicio_de_salida(&mut self) {
        let linea = self.linea_eterna_del_cursor();
        if let Some(m) = self.marca_actual() {
            m.salida = Some(linea);
            m.empezo = Some(Instant::now());
        }
    }

    /// `D`: terminó el comando, con su código de salida si se informa.
    pub fn marcar_fin_de_comando(&mut self, codigo: Option<i32>) {
        if let Some(m) = self.marca_actual()
            && m.codigo.is_none()
        {
            m.codigo = codigo;
            m.duracion = m.empezo.map(|i| i.elapsed());
            self.terminado = m.duracion.map(|d| (d, codigo));
        }
    }

    /// Olvida las marcas y despliega las salidas desde esa fila de la pantalla: su texto se borró.
    pub(super) fn olvidar_bloques_desde(&mut self, fila: usize) {
        if self.en_alterna() {
            return;
        }
        let desde = self.descartadas + self.historial.len() + fila;
        // El comando en curso sigue: lo que escriba desde aquí es suyo y no del anterior.
        let en_curso = self
            .marcas
            .last()
            .filter(|m| m.inicio >= desde && m.codigo.is_none() && m.duracion.is_none())
            .map(|m| Marca {
                salida: Some(desde),
                empezo: m.empezo,
                ..Marca::nueva(desde)
            });
        self.marcas.retain(|m| m.inicio < desde);
        self.marcas.extend(en_curso);
        self.pliegues.retain(|p| p.end <= desde);
    }

    pub(super) fn olvidar_bloques(&mut self) {
        self.marcas.clear();
        self.pliegues.clear();
    }

    // --- Líneas a la vista ---

    /// Líneas plegadas que hay antes de una línea absoluta.
    fn plegadas_antes(&self, absoluta: usize) -> usize {
        if self.en_alterna() {
            return 0;
        }
        let hasta = self.descartadas + absoluta;
        self.pliegues
            .iter()
            .map(|p| {
                p.end
                    .min(hasta)
                    .saturating_sub(p.start.max(self.descartadas))
            })
            .sum()
    }

    /// Cuánto se puede retroceder: las líneas que no caben en la pantalla.
    pub fn max_desplazamiento(&self) -> usize {
        if self.en_alterna() {
            return 0;
        }
        let total = self.total_lineas();
        (total - self.plegadas_antes(total)).saturating_sub(self.filas)
    }

    /// Línea absoluta que se ve en una fila de la pantalla. Con salidas plegadas puede ir más allá
    /// de la última: esa fila está vacía.
    pub(super) fn linea_absoluta(&self, fila_visible: usize) -> usize {
        if self.pliegues.is_empty() || self.en_alterna() {
            return self.historial.len() - self.desplazamiento + fila_visible;
        }
        let mut eterna =
            self.descartadas + self.max_desplazamiento() - self.desplazamiento + fila_visible;
        for p in &self.pliegues {
            let inicio = p.start.max(self.descartadas);
            if inicio <= eterna {
                eterna += p.end.saturating_sub(inicio);
            } else {
                break;
            }
        }
        eterna - self.descartadas
    }

    /// Fila de la pantalla donde se ve la línea absoluta, si está a la vista.
    pub fn fila_visible_de(&self, absoluta: usize) -> Option<usize> {
        let eterna = self.descartadas + absoluta;
        if !self.en_alterna() && self.pliegues.iter().any(|p| p.contains(&eterna)) {
            return None;
        }
        let visible = absoluta - self.plegadas_antes(absoluta) + self.desplazamiento;
        let primera = if self.en_alterna() {
            self.historial.len()
        } else {
            self.max_desplazamiento()
        };
        let fila = visible.checked_sub(primera)?;
        (fila < self.filas).then_some(fila)
    }

    /// Fila de la pantalla donde se ve el cursor.
    pub fn fila_visible_del_cursor(&self) -> Option<usize> {
        self.fila_visible_de(self.historial.len() + self.cursor.1)
    }

    /// Mueve la vista para que la línea absoluta quede en la fila indicada, si se puede.
    fn llevar_a_fila(&mut self, absoluta: usize, fila: usize) {
        let maximo = self.max_desplazamiento() as isize;
        let visible = (absoluta - self.plegadas_antes(absoluta)) as isize;
        let deseado = maximo + fila as isize - visible;
        self.desplazamiento = deseado.clamp(0, maximo) as usize;
    }

    /// Desplaza la vista para que la línea absoluta quede hacia el centro de la pantalla. Si está
    /// en una salida plegada, la despliega.
    pub fn mostrar_linea(&mut self, absoluta: usize) {
        if self.en_alterna() {
            return;
        }
        let eterna = self.descartadas + absoluta;
        self.pliegues.retain(|p| !p.contains(&eterna));
        self.llevar_a_fila(absoluta, self.filas / 2);
    }

    /// Un programa que sube a escribir sobre una salida plegada la despliega: si no, no se vería lo
    /// que escribe.
    pub(super) fn desplegar_bajo_el_cursor(&mut self) {
        if !self.pliegues.is_empty() && !self.en_alterna() {
            let linea = self.linea_eterna_del_cursor();
            self.pliegues.retain(|p| p.end <= linea);
        }
    }

    // --- Comandos ---

    /// Los comandos que se escribieron en filas que ahora se ven. Un prompt puede ocupar varias
    /// líneas (Starship empieza con una en blanco): cuenta la última.
    pub fn bloques_visibles(&self) -> Vec<Bloque> {
        if self.en_alterna() {
            return Vec::new();
        }
        let primera = self.descartadas + self.linea_absoluta(0);
        let mut bloques = Vec::new();
        for (indice, m) in self.marcas.iter().enumerate().rev() {
            let linea = m.fila_del_comando();
            if linea < primera {
                break;
            }
            if let Some(fila) = self.fila_visible_de(linea - self.descartadas) {
                bloques.push(Bloque {
                    indice,
                    fila,
                    codigo: m.codigo,
                    duracion: m.duracion,
                    plegadas: self.pliegue_de(indice).map(|p| p.len()),
                });
            }
        }
        bloques
    }

    /// Lleva el prompt anterior (o el siguiente) a la primera fila de la vista.
    /// Pasado el último, vuelve a la pantalla en vivo.
    pub fn saltar_marca(&mut self, adelante: bool) {
        if self.en_alterna() {
            return;
        }
        let arriba = self.descartadas + self.linea_absoluta(0);
        let mut lineas = self.marcas.iter().map(|m| m.inicio);
        let destino = if adelante {
            lineas.find(|&l| l > arriba)
        } else {
            lineas.rfind(|&l| l < arriba && l >= self.descartadas)
        };
        match destino {
            // Un prompt que ya está en la pantalla en vivo no puede quedar arriba del todo.
            Some(linea) => self.llevar_a_fila(linea - self.descartadas, 0),
            None if adelante => self.ir_al_final(),
            None => {}
        }
    }

    /// Líneas eternas de la salida de un comando, sin las vacías del final.
    fn salida_de(&self, indice: usize) -> Option<Range<usize>> {
        let marca = self.marcas.get(indice)?;
        marca.inicio.checked_sub(self.descartadas)?;
        let desde = if let Some(mut linea) = marca.comando {
            while self.fila_envuelta(linea - self.descartadas) {
                linea += 1;
            }
            (linea + 1).max(marca.salida.unwrap_or(0))
        } else {
            marca.salida?.max(marca.inicio)
        };
        let mut hasta = self
            .marcas
            .get(indice + 1)
            .map_or_else(|| self.linea_eterna_del_cursor(), |m| m.inicio);
        let en_blanco = |l: usize| {
            self.linea(l - self.descartadas)
                .is_none_or(|celdas| celdas.iter().all(|c| c.caracter == ' '))
        };
        while hasta > desde && en_blanco(hasta - 1) {
            hasta -= 1;
        }
        (hasta > desde).then_some(desde..hasta)
    }

    pub fn tiene_salida(&self, indice: usize) -> bool {
        self.salida_de(indice).is_some()
    }

    /// La salida que se puede plegar: la de un comando terminado cuya fila sigue a la vista.
    fn plegable(&self, indice: usize) -> Option<Range<usize>> {
        // El último todavía puede estar escribiendo.
        if self.en_alterna() || indice + 1 >= self.marcas.len() {
            return None;
        }
        self.salida_de(indice)
            .filter(|s| s.start > self.marcas[indice].fila_del_comando())
    }

    pub fn se_puede_plegar(&self, indice: usize) -> bool {
        self.plegable(indice).is_some()
    }

    /// Selecciona la salida de un comando; devuelve si tenía alguna.
    pub fn seleccionar_salida(&mut self, indice: usize) -> bool {
        let Some(salida) = self.salida_de(indice) else {
            return false;
        };
        self.seleccion = Some(Seleccion {
            ancla: (0, salida.start - self.descartadas),
            extremo: (
                self.columnas.saturating_sub(1),
                salida.end - 1 - self.descartadas,
            ),
        });
        true
    }

    /// El final de la salida del último comando que terminó.
    pub fn texto_de_la_ultima_salida(&self) -> Option<String> {
        const MAX_FILAS: usize = 60;
        // Tras el que terminó puede estar ya la marca del siguiente prompt.
        let terminado = self.marcas.iter().rposition(|m| m.codigo.is_some())?;
        let salida = self.salida_de(terminado)?;
        let fin = salida.end - 1 - self.descartadas;
        let inicio = (salida.start - self.descartadas).max(fin.saturating_sub(MAX_FILAS));
        self.texto_entre(((0, inicio), (self.columnas.saturating_sub(1), fin)))
    }

    /// Selecciona la salida del último comando que tuvo alguna; devuelve si encontró una.
    pub fn seleccionar_ultima_salida(&mut self) -> bool {
        !self.en_alterna()
            && (0..self.marcas.len())
                .rev()
                .any(|indice| self.seleccionar_salida(indice))
    }

    /// Lo escrito en un comando de una sola línea, sin espacios al inicio ni al final, para volver a
    /// usarlo.
    pub fn celdas_de_comando(&self, indice: usize) -> Option<Vec<Celda>> {
        let marca = self.marcas.get(indice)?;
        let mut linea = marca.comando?.checked_sub(self.descartadas)?;
        let mut columna = marca.columna;
        let mut celdas = Vec::new();
        loop {
            celdas.extend(self.linea(linea)?.iter().skip(columna).copied());
            if !self.fila_envuelta(linea) {
                break;
            }
            linea += 1;
            columna = 0;
        }
        // Si la salida no empieza justo después, el comando tenía más líneas.
        let siguiente = self.descartadas + linea + 1;
        if marca.salida.is_some_and(|s| s > siguiente) {
            return None;
        }
        let desde = celdas.iter().position(|c| c.caracter != ' ')?;
        let hasta = celdas.iter().rposition(|c| c.caracter != ' ')?;
        celdas.truncate(hasta + 1);
        celdas.drain(..desde);
        celdas.retain(|c| c.caracter != CONTINUACION);
        Some(celdas)
    }

    /// El shell espera un comando y todavía no se escribió nada.
    pub fn prompt_vacio(&self) -> bool {
        !self.en_alterna()
            && self.marcas.last().is_some_and(|m| {
                m.salida.is_none()
                    && m.comando == Some(self.linea_eterna_del_cursor())
                    && m.columna == self.cursor.0
            })
    }

    /// No hay texto desde el cursor hasta el final de su fila: con Inicio, el cursor vuelve al
    /// principio de lo escrito.
    pub fn nada_tras_el_cursor(&self) -> bool {
        (self.cursor.0..self.columnas).all(|c| self.celda(c, self.cursor.1).caracter == ' ')
    }

    /// A la izquierda del cursor hay algo que parece un prompt, para los shells que no lo anuncian.
    pub fn parece_prompt(&self) -> bool {
        let antes = (0..self.cursor.0).rev();
        let ultimo = antes
            .map(|columna| self.celda(columna, self.cursor.1).caracter)
            .find(|c| *c != ' ');
        !self.en_alterna() && ultimo.is_some_and(|c| "$#%>❯➜»λ".contains(c))
    }

    fn pliegue_de(&self, indice: usize) -> Option<&Range<usize>> {
        let marca = self.marcas.get(indice)?;
        let hasta = self.marcas.get(indice + 1)?.inicio;
        self.pliegues
            .iter()
            .find(|p| p.start > marca.inicio && p.end <= hasta)
    }

    /// Pliega la salida de un comando que ya terminó, o la despliega. La fila del comando no se
    /// mueve de su lugar si hay con qué llenar la pantalla. Devuelve si cambió algo.
    pub fn alternar_pliegue(&mut self, indice: usize) -> bool {
        let Some(comando) = self
            .marcas
            .get(indice)
            .and_then(|m| m.fila_del_comando().checked_sub(self.descartadas))
        else {
            return false;
        };
        let fila = self.fila_visible_de(comando);
        if let Some(pliegue) = self.pliegue_de(indice).cloned() {
            self.pliegues.retain(|p| *p != pliegue);
        } else {
            let Some(salida) = self.plegable(indice) else {
                return false;
            };
            let lugar = self.pliegues.partition_point(|p| p.start < salida.start);
            self.pliegues.insert(lugar, salida);
        }
        match fila {
            Some(fila) => self.llevar_a_fila(comando, fila),
            None => self.desplazamiento = self.desplazamiento.min(self.max_desplazamiento()),
        }
        true
    }

    /// Pliega o despliega la salida del último comando terminado que tuvo alguna.
    pub fn alternar_ultimo_pliegue(&mut self) -> bool {
        (0..self.marcas.len())
            .rev()
            .any(|indice| self.alternar_pliegue(indice))
    }
}

#[cfg(test)]
mod pruebas {
    use super::super::Grilla;
    use crate::terminal::parser::Emulador;

    /// Comandos `c0`, `c1`… con la cantidad de líneas de salida indicada, y un prompt al final.
    fn sesion(columnas: usize, filas: usize, limite: usize, salidas: &[usize]) -> Grilla {
        let mut g = Grilla::con_limite(columnas, filas, limite);
        let mut texto = String::new();
        for (i, lineas) in salidas.iter().enumerate() {
            texto += &format!("\x1b]133;A\x07$ \x1b]133;B\x07c{i}\r\n\x1b]133;C\x07");
            for l in 0..*lineas {
                texto += &format!("s{i}.{l}\r\n");
            }
            texto += "\x1b]133;D;0\x07";
        }
        texto += "\x1b]133;A\x07$ \x1b]133;B\x07";
        Emulador::nuevo().procesar(&mut g, texto.as_bytes());
        g
    }

    fn pantalla(g: &Grilla) -> Vec<String> {
        (0..g.filas)
            .map(|f| {
                let fila: String = (0..g.columnas)
                    .map(|c| g.celda_visible(c, f).caracter)
                    .collect();
                fila.trim_end().to_owned()
            })
            .collect()
    }

    #[test]
    fn plegar_oculta_la_salida_y_trae_lo_anterior_a_la_vista() {
        let mut g = sesion(10, 5, 100, &[2, 3]);
        assert_eq!(pantalla(&g), ["$ c1", "s1.0", "s1.1", "s1.2", "$"]);
        assert!(g.alternar_ultimo_pliegue());
        assert_eq!(pantalla(&g), ["$ c0", "s0.0", "s0.1", "$ c1", "$"]);
        assert_eq!(g.max_desplazamiento(), 0);
        assert_eq!(g.fila_visible_del_cursor(), Some(4));
        let bloques = g.bloques_visibles();
        assert_eq!(bloques[1].plegadas, Some(3));
        assert_eq!(bloques[1].fila, 3);

        // Plegado todo, sobran filas: quedan vacías al final.
        assert!(g.alternar_pliegue(0));
        assert_eq!(pantalla(&g), ["$ c0", "$ c1", "$", "", ""]);
        // Al desplegar, el comando se queda en su fila; lo demás se ve retrocediendo menos.
        assert!(g.alternar_pliegue(0) && g.alternar_pliegue(1));
        assert_eq!(pantalla(&g)[3], "$ c1");
        g.ir_al_final();
        assert_eq!(pantalla(&g), ["$ c1", "s1.0", "s1.1", "s1.2", "$"]);
        // El comando en curso no se pliega.
        assert!(!g.alternar_pliegue(2));
    }

    #[test]
    fn la_vista_y_las_filas_coinciden_con_pliegues_y_desplazamiento() {
        let mut g = sesion(10, 4, 100, &[3, 4, 2, 5]);
        g.alternar_pliegue(1);
        g.alternar_pliegue(2);
        for atras in 0..=g.max_desplazamiento() {
            g.ir_al_final();
            g.desplazar_vista(atras as isize);
            for fila in 0..4 {
                assert_eq!(g.fila_visible_de(g.linea_absoluta(fila)), Some(fila));
            }
        }
        assert_eq!(pantalla(&g), ["$ c0", "s0.0", "s0.1", "s0.2"]);
        // Buscar dentro de una salida plegada la despliega.
        let oculta = g.buscar("s1.2", true)[0].linea;
        assert_eq!(g.fila_visible_de(oculta), None);
        g.mostrar_linea(oculta);
        assert!(g.fila_visible_de(oculta).is_some());
    }

    #[test]
    fn los_pliegues_siguen_en_su_sitio_cuando_el_historial_descarta_lineas() {
        for limite in [0, 6] {
            let mut g = sesion(10, 5, limite, &[1, 2]);
            assert!(g.alternar_ultimo_pliegue());
            let mut e = Emulador::nuevo();
            for _ in 0..3 {
                e.procesar(&mut g, b"x\r\n");
                let vista = pantalla(&g);
                assert!(!vista.iter().any(|l| l.starts_with("s1")), "{vista:?}");
            }
            for _ in 0..40 {
                e.procesar(&mut g, b"y\r\n");
            }
            assert_eq!(pantalla(&g), ["y", "y", "y", "y", ""]);
            assert_eq!(g.max_desplazamiento(), limite);
            assert!(!g.alternar_pliegue(0));
        }
    }

    #[test]
    fn lo_que_se_borra_o_se_reescribe_no_queda_oculto() {
        let mut g = sesion(10, 6, 100, &[3]);
        g.alternar_pliegue(0);
        Emulador::nuevo().procesar(&mut g, b"\x1b[Huno\r\ndos\r\ntres");
        assert_eq!(pantalla(&g)[..3], ["uno0", "dos0", "tres"]);

        let mut g = sesion(10, 6, 100, &[3]);
        g.alternar_pliegue(0);
        Emulador::nuevo().procesar(&mut g, b"\x1b[2J\x1b[Huno\r\ndos");
        assert_eq!(pantalla(&g)[..3], ["uno", "dos", ""]);
        assert!(g.bloques_visibles().iter().all(|b| b.plegadas.is_none()));
    }

    #[test]
    fn un_prompt_que_termina_antes_de_empezar_no_se_pliega_dos_veces() {
        let mut g = Grilla::nueva(20, 30);
        let salida = format!(
            "{}\x1b]133;A\x07\x1b[1;1H\x1b]133;B\x07\x1b[27;1H\x1b]133;A\x07",
            "x\r\n".repeat(25)
        );
        Emulador::nuevo().procesar(&mut g, salida.as_bytes());
        for _ in 0..3 {
            g.alternar_ultimo_pliegue();
            assert_eq!(g.max_desplazamiento(), 0);
        }
    }

    #[test]
    fn lo_que_escribe_un_comando_que_limpia_la_pantalla_no_es_del_anterior() {
        let mut g = Grilla::nueva(10, 6);
        let texto = "\x1b]133;A\x07$ \x1b]133;B\x07a\r\n\x1b]133;C\x07uno\r\n\x1b]133;D;0\x07\
                     \x1b]133;A\x07$ \x1b]133;B\x07b\r\n\x1b]133;C\x07\x1b[3;1H\x1b[J\x1b[2J\x1b[H\
                     dos\r\ntres\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07";
        Emulador::nuevo().procesar(&mut g, texto.as_bytes());
        assert!(g.seleccionar_ultima_salida());
        assert_eq!(g.texto_seleccionado().as_deref(), Some("dos\ntres"));
        assert_eq!(g.marcas.len(), 2);
    }

    #[test]
    fn un_shell_que_no_anuncia_el_fin_del_prompt_tambien_se_copia_y_se_pliega() {
        let mut g = Grilla::nueva(10, 6);
        let texto = "\x1b]133;A\x07> ls\r\n\x1b]133;C\x07uno\r\n\x1b]133;D;0\x07\x1b]133;A\x07> ";
        Emulador::nuevo().procesar(&mut g, texto.as_bytes());
        assert!(g.seleccionar_ultima_salida());
        assert_eq!(g.texto_seleccionado().as_deref(), Some("uno"));
        assert!(g.alternar_ultimo_pliegue());
        assert_eq!(pantalla(&g)[..2], ["> ls", ">"]);
    }

    #[test]
    fn una_pregunta_del_arranque_no_parece_un_prompt() {
        let parece = |texto: &str| {
            let mut g = Grilla::nueva(40, 3);
            Emulador::nuevo().procesar(&mut g, texto.as_bytes());
            g.parece_prompt()
        };
        assert!(parece("ana@pc:~$ ") && parece("~\r\n❯ "));
        assert!(!parece("Enter passphrase for id_rsa: ") && !parece("¿Actualizar? [S/n] "));
        assert!(!parece(""));
    }

    #[test]
    fn el_comando_se_recupera_aunque_ocupe_dos_filas() {
        let mut g = Grilla::nueva(8, 6);
        let mut e = Emulador::nuevo();
        e.procesar(&mut g, b"\x1b]133;A\x07$ \x1b]133;B\x07");
        assert!(g.prompt_vacio());
        e.procesar(&mut g, b"cargo test");
        assert!(!g.prompt_vacio());
        e.procesar(&mut g, b"\r\n\x1b]133;C\x07ok\r\n");
        let comando: String = g
            .celdas_de_comando(0)
            .unwrap()
            .iter()
            .map(|c| c.caracter)
            .collect();
        assert_eq!(comando, "cargo test");
        assert!(g.seleccionar_ultima_salida());
        assert_eq!(g.texto_seleccionado().as_deref(), Some("ok"));
        // Un comando de varias líneas no se ofrece: se repetiría a medias.
        e.procesar(
            &mut g,
            b"\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07a {\r\n>> }\r\n\x1b]133;C\x07",
        );
        assert!(g.celdas_de_comando(1).is_none());
        assert!(g.bloques_visibles().iter().any(|b| b.duracion.is_some()));
    }
}
