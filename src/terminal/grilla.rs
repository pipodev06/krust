//! Grilla de celdas: lo que la terminal muestra en pantalla.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use unicode_width::UnicodeWidthChar;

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
    /// Marca la última celda de una fila que sigue en la fila de abajo (línea partida por ancho).
    pub const ENVUELTA: u8 = 64;
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Estilo {
    pub primer_plano: Color,
    pub fondo: Color,
    pub atributos: u8,
    /// Hipervínculo de la celda (OSC 8): posición en `Grilla::enlaces` más uno; 0 es ninguno.
    pub enlace: u16,
}

impl Estilo {
    pub fn tiene(self, atributo: u8) -> bool {
        self.atributos & atributo != 0
    }
}

/// Carácter de la segunda celda de un carácter ancho (emoji, CJK).
pub const CONTINUACION: char = '\0';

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
            enlace: 0,
        },
    };
}

/// Qué eventos de ratón quiere recibir el programa que corre en la terminal.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
pub enum ModoRaton {
    #[default]
    Ninguno,
    /// Modo 1000: pulsar y soltar.
    Pulsacion,
    /// Modo 1002: además, mover con un botón pulsado.
    Arrastre,
    /// Modo 1003: además, todo movimiento.
    Movimiento,
}

/// Una coincidencia de búsqueda: línea absoluta, columna de inicio y ancho en celdas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Coincidencia {
    pub linea: usize,
    pub columna: usize,
    pub largo: usize,
}

/// Máximo de coincidencias que se reúnen; más allá no aporta y cuesta memoria.
const MAX_COINCIDENCIAS: usize = 5000;

fn plegar(c: char, distinguir: bool) -> char {
    if distinguir {
        c
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

/// Forma del cursor (DECSCUSR).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FormaCursor {
    #[default]
    Bloque,
    Subrayado,
    Barra,
}

/// Pantalla principal guardada mientras se usa la pantalla alterna.
struct PrincipalGuardada {
    celdas: Vec<Celda>,
    cursor: (usize, usize),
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
    /// Se llenó la última columna: el cursor sigue sobre ella y el salto de línea espera al
    /// siguiente carácter. Guarda dónde estaba el cursor; si se movió, ya no cuenta.
    salto_pendiente: Option<(usize, usize)>,
    /// Último carácter escrito, para repetirlo (`CSI b`).
    ultimo_caracter: Option<char>,
    /// Líneas que salieron por arriba de la pantalla, de la más antigua a la más reciente.
    historial: VecDeque<Vec<Celda>>,
    limite_historial: usize,
    /// Cuántas líneas hacia atrás está mirando el usuario (0 = pantalla en vivo).
    desplazamiento: usize,
    seleccion: Option<Seleccion>,
    /// Región de desplazamiento (DECSTBM): primera y última fila, ambas incluidas.
    region: (usize, usize),
    /// Mientras es `Some`, se está en la pantalla alterna (`vim`, `less`, `htop`)
    /// y aquí está la pantalla normal, esperando a que el programa termine.
    principal_guardada: Option<PrincipalGuardada>,
    /// Modo 2004: el texto pegado se envuelve entre marcas para que el programa lo distinga.
    pub pegado_con_corchetes: bool,
    /// Modo 1 (DECCKM): las flechas se envían como `ESC O A` en vez de `ESC [ A`.
    pub teclas_cursor_aplicacion: bool,
    /// Modo 7: al llegar al borde derecho el texto continúa en la línea siguiente.
    pub autoajuste: bool,
    /// Juego de caracteres de dibujo de líneas (`ESC ( 0`).
    pub juego_graficos: bool,
    pub modo_raton: ModoRaton,
    /// Modo 1006: los eventos de ratón se envían en formato SGR (sin límite de columnas).
    pub raton_sgr: bool,
    /// Modo 1004: avisar al programa cuando la ventana gana o pierde el foco.
    pub reportar_foco: bool,
    /// Forma que pidió el programa (DECSCUSR); `None` usa la de la configuración.
    pub forma_cursor_app: Option<FormaCursor>,
    /// Parpadeo que pidió el programa; `None` usa el de la configuración.
    pub parpadeo_app: Option<bool>,
    /// Título pedido por el programa (OSC 0 y 2).
    pub titulo: String,
    /// Carpeta actual si el shell la anuncia (OSC 7 u OSC 9;9).
    pub directorio: String,
    /// El programa envió BEL (0x07); el panel lo recoge para avisar al usuario.
    pub campana: bool,
    /// Direcciones de los hipervínculos (OSC 8) vistos hasta ahora.
    enlaces: Vec<Arc<str>>,
    /// Identificador de cada dirección en uso.
    id_de_enlace: HashMap<Arc<str>, u16>,
    /// Identificadores cuyo texto ya no está ni en la pantalla ni en el historial.
    enlaces_libres: Vec<u16>,
    /// Enlaces nuevos que se ignoran antes de volver a buscar identificadores libres.
    enlaces_por_ignorar: usize,
    /// Texto que un programa pidió copiar al portapapeles (OSC 52); la aplicación lo recoge.
    pub portapapeles_osc52: Option<String>,
    /// Aviso que un programa pidió mostrar (OSC 9 y 777); la aplicación lo recoge.
    pub mensaje: Option<String>,
    /// Recompone las líneas partidas al cambiar el ancho; si no, se recortan o se rellenan.
    pub reflujo: bool,
    /// Marcas de prompt que anuncia el shell (OSC 133), de la más antigua a la más reciente.
    pub marcas: Vec<Marca>,
}

/// Un comando según las marcas del shell. Todas las posiciones son líneas absolutas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marca {
    /// Línea donde empieza el prompt.
    pub inicio: usize,
    /// Línea donde termina el prompt y se escribe el comando.
    pub comando: Option<usize>,
    /// Línea donde empieza la salida, si el shell la anuncia.
    pub salida: Option<usize>,
    /// Código de salida del comando, cuando terminó y el shell lo informa.
    pub codigo: Option<i32>,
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

/// Cambia el tamaño de un bloque de celdas recortando o rellenando desde la esquina
/// superior izquierda.
/// Rangos de una línea lógica al partirla en filas de `ancho` celdas sin separar un carácter
/// ancho de su celda de continuación.
fn partir(linea: &[Celda], ancho: usize) -> Vec<(usize, usize)> {
    let mut trozos = Vec::new();
    let mut inicio = 0;
    loop {
        let mut fin = (inicio + ancho).min(linea.len());
        if fin < linea.len() && linea[fin].caracter == CONTINUACION && fin > inicio + 1 {
            fin -= 1;
        }
        trozos.push((inicio, fin));
        inicio = fin;
        if inicio >= linea.len() {
            break;
        }
    }
    trozos
}

fn ajustar_simple(
    celdas: &[Celda],
    (columnas, filas): (usize, usize),
    (nuevas_columnas, nuevas_filas): (usize, usize),
) -> Vec<Celda> {
    let mut nuevas = vec![Celda::VACIA; nuevas_columnas * nuevas_filas];
    for fila in 0..filas.min(nuevas_filas) {
        for columna in 0..columnas.min(nuevas_columnas) {
            nuevas[fila * nuevas_columnas + columna] = celdas[fila * columnas + columna];
        }
    }
    nuevas
}

/// Traduce un carácter ASCII al de dibujo de líneas (juego DEC especial).
fn dibujo_de_lineas(c: char) -> char {
    match c {
        'j' => '┘',
        'k' => '┐',
        'l' => '┌',
        'm' => '└',
        'n' => '┼',
        'q' => '─',
        't' => '├',
        'u' => '┤',
        'v' => '┴',
        'w' => '┬',
        'x' => '│',
        'a' => '▒',
        '`' => '◆',
        'f' => '°',
        'g' => '±',
        '~' => '·',
        otro => otro,
    }
}

impl Grilla {
    #[cfg(test)]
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
            salto_pendiente: None,
            ultimo_caracter: None,
            historial: VecDeque::new(),
            limite_historial,
            desplazamiento: 0,
            seleccion: None,
            region: (0, filas.saturating_sub(1)),
            principal_guardada: None,
            pegado_con_corchetes: false,
            teclas_cursor_aplicacion: false,
            autoajuste: true,
            juego_graficos: false,
            modo_raton: ModoRaton::Ninguno,
            raton_sgr: false,
            reportar_foco: false,
            forma_cursor_app: None,
            parpadeo_app: None,
            titulo: String::new(),
            directorio: String::new(),
            campana: false,
            enlaces: Vec::new(),
            id_de_enlace: HashMap::new(),
            enlaces_libres: Vec::new(),
            enlaces_por_ignorar: 0,
            portapapeles_osc52: None,
            mensaje: None,
            reflujo: true,
            marcas: Vec::new(),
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

    /// Ancho en celdas del carácter visible en esa posición: 2 si es ancho, 1 si no.
    pub fn ancho_visible(&self, columna: usize, fila: usize) -> usize {
        if columna + 1 < self.columnas
            && self.celda_visible(columna + 1, fila).caracter == CONTINUACION
        {
            2
        } else {
            1
        }
    }

    /// Busca `consulta` en el historial y la pantalla (solo la pantalla si hay una alterna).
    pub fn buscar(&self, consulta: &str, distinguir: bool) -> Vec<Coincidencia> {
        let buscado: Vec<char> = consulta.chars().map(|c| plegar(c, distinguir)).collect();
        let n = buscado.len();
        let mut encontradas = Vec::new();
        if n == 0 {
            return encontradas;
        }
        let desde = if self.en_alterna() {
            self.historial.len()
        } else {
            0
        };
        // De abajo hacia arriba: si hay demasiadas, se conservan las más recientes.
        for absoluta in (desde..self.historial.len() + self.filas).rev() {
            let en_esta_linea = encontradas.len();
            let Some(celdas) = self.linea(absoluta) else {
                continue;
            };
            // Letras con su columna: la segunda celda de un carácter ancho no cuenta.
            let letras: Vec<(char, usize)> = celdas
                .iter()
                .enumerate()
                .filter(|(_, c)| c.caracter != CONTINUACION)
                .map(|(i, c)| (plegar(c.caracter, distinguir), i))
                .collect();
            let mut i = 0;
            while i + n <= letras.len() {
                if letras[i..i + n]
                    .iter()
                    .map(|l| l.0)
                    .eq(buscado.iter().copied())
                {
                    let columna = letras[i].1;
                    let ultima = letras[i + n - 1].1;
                    let ancho = if celdas
                        .get(ultima + 1)
                        .is_some_and(|c| c.caracter == CONTINUACION)
                    {
                        2
                    } else {
                        1
                    };
                    encontradas.push(Coincidencia {
                        linea: absoluta,
                        columna,
                        largo: ultima + ancho - columna,
                    });
                    i += n;
                } else {
                    i += 1;
                }
            }
            encontradas[en_esta_linea..].reverse();
            if encontradas.len() >= MAX_COINCIDENCIAS {
                encontradas.truncate(MAX_COINCIDENCIAS);
                break;
            }
        }
        encontradas.reverse();
        encontradas
    }

    /// Desplaza la vista para que la línea absoluta quede hacia el centro de la pantalla.
    pub fn mostrar_linea(&mut self, absoluta: usize) {
        if self.en_alterna() {
            return;
        }
        let historial = self.historial.len() as isize;
        let deseado = historial + (self.filas / 2) as isize - absoluta as isize;
        self.desplazamiento = deseado.clamp(0, historial) as usize;
    }

    /// Fila de la pantalla donde se ve la línea absoluta, si está a la vista.
    pub fn fila_visible_de(&self, absoluta: usize) -> Option<usize> {
        let fila = (absoluta + self.desplazamiento).checked_sub(self.historial.len())?;
        (fila < self.filas).then_some(fila)
    }

    /// Líneas absolutas disponibles: el historial más la pantalla.
    pub fn total_lineas(&self) -> usize {
        self.historial.len() + self.filas
    }

    /// Los caracteres de una línea absoluta, uno por celda (`'\0'` en la segunda celda de un
    /// carácter ancho). Sirve para analizar el texto sin pasar por el dibujo.
    pub fn linea_en_caracteres(&self, absoluta: usize) -> Option<Vec<char>> {
        let celdas = self.linea(absoluta)?;
        let mut caracteres: Vec<char> = celdas.iter().map(|c| c.caracter).collect();
        caracteres.resize(self.columnas, ' ');
        Some(caracteres)
    }

    pub fn lineas_historial(&self) -> usize {
        self.historial.len()
    }

    pub fn desplazamiento(&self) -> usize {
        self.desplazamiento
    }

    /// Mueve la vista: positivo hacia el pasado, negativo hacia lo reciente.
    /// En la pantalla alterna no hay historial que recorrer.
    pub fn desplazar_vista(&mut self, lineas: isize) {
        if self.en_alterna() {
            return;
        }
        let nuevo = self.desplazamiento as isize + lineas;
        self.desplazamiento = nuevo.clamp(0, self.historial.len() as isize) as usize;
    }

    pub fn ir_al_final(&mut self) {
        self.desplazamiento = 0;
    }

    fn guardar_en_historial(&mut self, mut linea: Vec<Celda>) {
        if self.limite_historial == 0 {
            return;
        }
        // Las celdas vacías del final no se guardan: ahorran memoria y se leen como vacías.
        while linea
            .last()
            .is_some_and(|c| c.caracter == ' ' && c.estilo == Estilo::default())
        {
            linea.pop();
        }
        linea.shrink_to_fit();
        self.historial.push_back(linea);
        if self.historial.len() > self.limite_historial {
            self.historial.pop_front();
            self.marcas.retain_mut(|m| {
                let retroceder = |l: &mut usize| *l = l.saturating_sub(1);
                if m.inicio == 0 {
                    return false;
                }
                retroceder(&mut m.inicio);
                m.comando = m.comando.map(|l| l.saturating_sub(1));
                m.salida = m.salida.map(|l| l.saturating_sub(1));
                true
            });
            // Todas las líneas absolutas retroceden un lugar.
            if let Some(s) = &mut self.seleccion {
                s.ancla.1 = s.ancla.1.saturating_sub(1);
                s.extremo.1 = s.extremo.1.saturating_sub(1);
            }
        }
    }

    // --- Pantalla alterna ---

    pub fn en_alterna(&self) -> bool {
        self.principal_guardada.is_some()
    }

    /// Cambia a una pantalla en blanco, guardando la actual (modos 47, 1047 y 1049).
    pub fn entrar_alterna(&mut self) {
        if self.en_alterna() {
            return;
        }
        self.salto_pendiente = None;
        let en_blanco = vec![Celda::VACIA; self.celdas.len()];
        let principal = std::mem::replace(&mut self.celdas, en_blanco);
        self.principal_guardada = Some(PrincipalGuardada {
            celdas: principal,
            cursor: self.cursor,
        });
        self.cursor = (0, 0);
        self.desplazamiento = 0;
        self.seleccion = None;
        self.region = (0, self.filas - 1);
    }

    /// Vuelve a la pantalla normal tal como estaba.
    pub fn salir_alterna(&mut self) {
        if let Some(principal) = self.principal_guardada.take() {
            self.salto_pendiente = None;
            self.celdas = principal.celdas;
            self.cursor = self.limitar(principal.cursor);
            self.seleccion = None;
            self.region = (0, self.filas - 1);
        }
    }

    /// Cambia el tamaño. Al achicar la altura, lo que sobra arriba pasa al historial;
    /// al agrandarla, se recuperan líneas del historial. El ancho recorta o rellena
    /// cada línea, o la recompone si `reflujo` está activo. La pantalla alterna solo se
    /// recorta o rellena: el programa se redibuja al recibir el aviso de tamaño.
    pub fn redimensionar(&mut self, columnas: usize, filas: usize) {
        let antes = (self.columnas, self.filas);
        let despues = (columnas, filas);

        if let Some(principal) = self.principal_guardada.take() {
            // La pantalla normal se ajusta como siempre, con su historial: lo que no cabe se
            // conserva y sigue ahí al salir del programa.
            self.salto_pendiente = None;
            let alterna = std::mem::replace(&mut self.celdas, principal.celdas);
            let cursor = std::mem::replace(&mut self.cursor, principal.cursor);
            self.redimensionar_con_historial(columnas, filas);
            self.principal_guardada = Some(PrincipalGuardada {
                celdas: std::mem::replace(
                    &mut self.celdas,
                    ajustar_simple(&alterna, antes, despues),
                ),
                cursor: self.cursor,
            });
            self.salto_pendiente = None;
            self.cursor = (
                cursor.0.min(columnas.saturating_sub(1)),
                cursor.1.min(filas.saturating_sub(1)),
            );
        } else {
            self.redimensionar_con_historial(columnas, filas);
        }

        self.columnas = columnas;
        self.filas = filas;
        self.region = (0, filas.saturating_sub(1));
        // Al cambiar el tamaño las líneas absolutas ya no coinciden con la selección.
        self.seleccion = None;
        self.cursor_guardado = self.limitar(self.cursor_guardado);
        self.desplazamiento = self.desplazamiento.min(self.historial.len());
    }

    fn redimensionar_con_historial(&mut self, columnas: usize, filas: usize) {
        if !self.reflujo || columnas == self.columnas || columnas == 0 || filas == 0 {
            self.ajustar_filas(columnas, filas);
        } else {
            self.reflujo(columnas, filas);
        }
    }

    /// Cambia el ancho recomponiendo las líneas: las que se partieron por falta de espacio
    /// vuelven a unirse y se parten de nuevo al ancho nuevo. El cursor sigue sobre el mismo texto.
    fn reflujo(&mut self, columnas: usize, filas: usize) {
        let anteriores = self.columnas;
        let columna_cursor = self.columna_logica();
        let en_historial = self.historial.len();
        let en_blanco = |c: &Celda| {
            c.caracter == ' '
                && c.estilo.atributos & !atributo::ENVUELTA == 0
                && c.estilo.primer_plano == Color::Predeterminado
                && c.estilo.fondo == Color::Predeterminado
        };
        // Última fila de la pantalla con algo escrito (o el cursor): lo de abajo es vacío.
        let ultima = (0..self.filas)
            .rev()
            .find(|&f| {
                self.celdas[f * anteriores..(f + 1) * anteriores]
                    .iter()
                    .any(|c| !en_blanco(c))
            })
            .unwrap_or(0)
            .max(self.cursor.1);

        // 1. Líneas lógicas: las filas unidas por la marca de «continúa en la siguiente».
        let mut logicas: Vec<Vec<Celda>> = Vec::new();
        let mut actual: Vec<Celda> = Vec::new();
        let mut cursor_logico: Option<(usize, usize)> = None;
        for absoluta in 0..en_historial + ultima + 1 {
            let fila: &[Celda] = if absoluta < en_historial {
                &self.historial[absoluta]
            } else {
                let f = absoluta - en_historial;
                &self.celdas[f * anteriores..(f + 1) * anteriores]
            };
            if absoluta == en_historial + self.cursor.1 {
                cursor_logico = Some((logicas.len(), actual.len() + columna_cursor));
            }
            let envuelta = fila
                .last()
                .is_some_and(|c| c.estilo.tiene(atributo::ENVUELTA));
            let mut contenido: Vec<Celda> = fila
                .iter()
                .map(|c| {
                    let mut c = *c;
                    c.estilo.atributos &= !atributo::ENVUELTA;
                    c
                })
                .collect();
            if !envuelta {
                while contenido.last().is_some_and(en_blanco) {
                    contenido.pop();
                }
            }
            actual.extend(contenido);
            if !envuelta {
                if let Some((l, desplazado)) = cursor_logico
                    && l == logicas.len()
                    && actual.len() < desplazado
                {
                    actual.resize(desplazado, Celda::VACIA);
                }
                logicas.push(std::mem::take(&mut actual));
            }
        }
        if !actual.is_empty() {
            logicas.push(actual);
        }

        // 2. Se parten al ancho nuevo, marcando las filas que continúan.
        let mut nuevas: Vec<Vec<Celda>> = Vec::new();
        let mut cursor_nuevo = (0, 0);
        for (i, linea) in logicas.iter().enumerate() {
            let trozos = partir(linea, columnas);
            let ultimo = trozos.len() - 1;
            for (k, &(inicio, fin)) in trozos.iter().enumerate() {
                if let Some((l, desplazado)) = cursor_logico
                    && l == i
                    && desplazado >= inicio
                    && (desplazado < fin || (k == ultimo && desplazado <= fin))
                {
                    cursor_nuevo = (desplazado - inicio, nuevas.len());
                }
                let mut fila = linea[inicio..fin].to_vec();
                if k < ultimo {
                    fila.resize(columnas, Celda::VACIA);
                    fila[columnas - 1].estilo.atributos |= atributo::ENVUELTA;
                }
                nuevas.push(fila);
            }
        }

        // 3. Lo que no cabe en la pantalla pasa al historial; el cursor debe quedar a la vista.
        let inicio_pantalla = nuevas.len().saturating_sub(filas).min(cursor_nuevo.1);
        let pantalla = nuevas.split_off(inicio_pantalla);
        self.historial.clear();
        self.marcas.clear();
        for linea in nuevas {
            self.guardar_en_historial(linea);
        }
        let mut celdas = Vec::with_capacity(columnas * filas);
        for f in 0..filas {
            if let Some(fila) = pantalla.get(f) {
                celdas.extend_from_slice(fila);
            }
            celdas.resize((f + 1) * columnas, Celda::VACIA);
        }
        self.celdas = celdas;
        self.fijar_columna_logica(cursor_nuevo.0, cursor_nuevo.1 - inicio_pantalla, columnas);
        self.desplazamiento = 0;
    }

    /// Cambia solo el alto (o el ancho sin recomponer): recorta o repone filas con el historial.
    fn ajustar_filas(&mut self, columnas: usize, filas: usize) {
        let mut lineas: Vec<Vec<Celda>> = self
            .celdas
            .chunks(self.columnas)
            .map(<[Celda]>::to_vec)
            .collect();
        let mut fila_cursor = self.cursor.1;
        let columna_cursor = self.columna_logica();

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
        let fila = fila_cursor.min(filas.saturating_sub(1));
        self.fijar_columna_logica(columna_cursor, fila, columnas);
    }

    /// Columna donde iría el siguiente carácter: una más allá del borde si la línea está llena.
    fn columna_logica(&self) -> usize {
        self.cursor.0 + usize::from(self.salto_pendiente == Some(self.cursor))
    }

    /// Lo inverso de `columna_logica`, para una pantalla de `columnas` de ancho.
    fn fijar_columna_logica(&mut self, columna: usize, fila: usize, columnas: usize) {
        self.cursor = (columna.min(columnas.saturating_sub(1)), fila);
        self.salto_pendiente = (columna >= columnas).then_some(self.cursor);
    }

    fn limitar(&self, (columna, fila): (usize, usize)) -> (usize, usize) {
        (
            columna.min(self.columnas.saturating_sub(1)),
            fila.min(self.filas.saturating_sub(1)),
        )
    }

    /// Celda en blanco con el fondo actual: así borra la mayoría de los terminales
    /// y así lo esperan programas como `vim` para pintar fondos de color.
    fn celda_borrada(&self) -> Celda {
        Celda {
            caracter: ' ',
            estilo: Estilo {
                primer_plano: Color::Predeterminado,
                fondo: self.estilo_actual.fondo,
                atributos: 0,
                enlace: 0,
            },
        }
    }

    /// Deja en blanco las celdas que quedarían partidas por escribir sobre `columna`
    /// (un carácter ancho ocupa dos celdas y no puede quedar a medias).
    fn liberar_ancho(&mut self, columna: usize, fila: usize) {
        let base = fila * self.columnas;
        if self.celdas[base + columna].caracter == CONTINUACION && columna > 0 {
            self.celdas[base + columna - 1] = Celda::VACIA;
        }
        if columna + 1 < self.columnas && self.celdas[base + columna + 1].caracter == CONTINUACION {
            self.celdas[base + columna + 1] = Celda::VACIA;
        }
    }

    /// Escribe un carácter en el cursor y lo avanza; al llegar al borde baja de línea.
    /// Los caracteres anchos ocupan dos celdas y los de ancho cero se ignoran.
    pub fn poner_caracter(&mut self, caracter: char) {
        let original = caracter;
        let caracter = if self.juego_graficos {
            dibujo_de_lineas(caracter)
        } else {
            caracter
        };
        let ancho = caracter.width().unwrap_or(0);
        if ancho == 0 || ancho > self.columnas {
            return;
        }
        self.ultimo_caracter = Some(original);
        let pendiente = self.salto_pendiente.take() == Some(self.cursor);
        if pendiente || self.cursor.0 + ancho > self.columnas {
            if self.autoajuste {
                let ultima = self.cursor.1 * self.columnas + self.columnas - 1;
                self.celdas[ultima].estilo.atributos |= atributo::ENVUELTA;
                self.cursor.0 = 0;
                self.salto_linea();
            } else {
                self.cursor.0 = self.columnas - ancho;
            }
        }
        let (columna, fila) = self.cursor;
        for desplazamiento in 0..ancho {
            self.liberar_ancho(columna + desplazamiento, fila);
        }
        let indice = fila * self.columnas + columna;
        self.celdas[indice] = Celda {
            caracter,
            estilo: self.estilo_actual,
        };
        if ancho == 2 {
            self.celdas[indice + 1] = Celda {
                caracter: CONTINUACION,
                estilo: self.estilo_actual,
            };
        }
        if self.cursor.0 + ancho < self.columnas {
            self.cursor.0 += ancho;
        } else {
            self.cursor.0 = self.columnas - 1;
            self.salto_pendiente = self.autoajuste.then_some(self.cursor);
        }
    }

    /// Escribe `n` veces más el último carácter, como mucho una pantalla.
    pub fn repetir_caracter(&mut self, n: usize) {
        if let Some(caracter) = self.ultimo_caracter {
            for _ in 0..n.min(self.celdas.len()) {
                self.poner_caracter(caracter);
            }
        }
    }

    /// Mueve el cursor dentro de su fila.
    pub fn mover_a_columna(&mut self, columna: usize) {
        self.mover_a(columna, self.cursor.1);
    }

    /// Baja el cursor una fila; al pie de la región de desplazamiento, sube todo.
    pub fn salto_linea(&mut self) {
        self.salto_pendiente = None;
        if self.cursor.1 == self.region.1 {
            self.desplazar_arriba();
        } else if self.cursor.1 + 1 < self.filas {
            self.cursor.1 += 1;
        }
    }

    /// Sube el cursor una fila; al tope de la región de desplazamiento, baja todo.
    pub fn indice_inverso(&mut self) {
        if self.cursor.1 == self.region.0 {
            self.desplazar_abajo();
        } else {
            self.cursor.1 = self.cursor.1.saturating_sub(1);
        }
    }

    /// Define la región de desplazamiento (filas desde 1, ambas incluidas) y lleva el
    /// cursor al inicio. Una región inválida se ignora.
    pub fn establecer_region(&mut self, arriba: usize, abajo: usize) {
        let arriba = arriba.max(1) - 1;
        let abajo = abajo.min(self.filas).max(1) - 1;
        if arriba < abajo {
            self.region = (arriba, abajo);
            self.cursor = (0, 0);
        }
    }

    /// Sube el contenido de la región una línea. Si la región empieza en la primera
    /// fila de la pantalla normal, la línea que sale pasa al historial; si el usuario
    /// estaba mirando el pasado, su vista se queda en el mismo texto.
    pub fn desplazar_arriba(&mut self) {
        let (arriba, abajo) = self.region;
        let columnas = self.columnas;
        if arriba == 0 && !self.en_alterna() {
            let primera = self.celdas[..columnas].to_vec();
            self.guardar_en_historial(primera);
            if self.desplazamiento > 0 {
                self.desplazamiento = (self.desplazamiento + 1).min(self.historial.len());
            }
        }
        self.celdas.copy_within(
            (arriba + 1) * columnas..(abajo + 1) * columnas,
            arriba * columnas,
        );
        let blanco = self.celda_borrada();
        self.celdas[abajo * columnas..(abajo + 1) * columnas].fill(blanco);
    }

    /// Filas de la región de desplazamiento: mover más que eso solo repetiría líneas vacías.
    pub fn alto_de_region(&self) -> usize {
        self.region.1 + 1 - self.region.0
    }

    /// Baja el contenido de la región una línea.
    pub fn desplazar_abajo(&mut self) {
        let (arriba, abajo) = self.region;
        let columnas = self.columnas;
        self.celdas
            .copy_within(arriba * columnas..abajo * columnas, (arriba + 1) * columnas);
        let blanco = self.celda_borrada();
        self.celdas[arriba * columnas..(arriba + 1) * columnas].fill(blanco);
    }

    /// Mueve el cursor a una posición absoluta, limitada a la grilla.
    pub fn mover_a(&mut self, columna: usize, fila: usize) {
        self.salto_pendiente = None;
        self.cursor = self.limitar((columna, fila));
    }

    pub fn guardar_cursor(&mut self) {
        self.cursor_guardado = self.cursor;
    }

    pub fn restaurar_cursor(&mut self) {
        self.salto_pendiente = None;
        self.cursor = self.limitar(self.cursor_guardado);
    }

    /// Borra parte de la línea del cursor: 0 hasta el final, 1 desde el inicio, 2 toda.
    pub fn borrar_en_linea(&mut self, modo: usize) {
        if modo == 0 {
            self.salto_pendiente = None;
        }
        let (columna, fila) = self.limitar(self.cursor);
        let base = fila * self.columnas;
        let rango = match modo {
            0 => base + columna..base + self.columnas,
            1 => base..base + columna + 1,
            _ => base..base + self.columnas,
        };
        let blanco = self.celda_borrada();
        self.celdas[rango].fill(blanco);
    }

    /// Borra parte de la pantalla: 0 desde el cursor, 1 hasta el cursor, 2 toda y
    /// 3 el historial (sin tocar la pantalla).
    pub fn borrar_pantalla(&mut self, modo: usize) {
        if modo == 3 {
            self.historial.clear();
            self.marcas.clear();
            self.desplazamiento = 0;
            self.seleccion = None;
            return;
        }
        let (columna, fila) = self.limitar(self.cursor);
        let cursor = fila * self.columnas + columna;
        let rango = match modo {
            0 => cursor..self.celdas.len(),
            1 => 0..cursor + 1,
            _ => 0..self.celdas.len(),
        };
        let blanco = self.celda_borrada();
        self.celdas[rango].fill(blanco);
    }

    /// Inserta `n` líneas en blanco en la fila del cursor, dentro de la región.
    pub fn insertar_lineas(&mut self, n: usize) {
        let (arriba, abajo) = self.region;
        let fila = self.cursor.1;
        if fila < arriba || fila > abajo {
            return;
        }
        let n = n.min(abajo + 1 - fila);
        let columnas = self.columnas;
        self.celdas.copy_within(
            fila * columnas..(abajo + 1 - n) * columnas,
            (fila + n) * columnas,
        );
        let blanco = self.celda_borrada();
        self.celdas[fila * columnas..(fila + n) * columnas].fill(blanco);
        self.mover_a_columna(0);
    }

    /// Elimina `n` líneas desde la fila del cursor, dentro de la región; lo de abajo sube.
    pub fn eliminar_lineas(&mut self, n: usize) {
        let (arriba, abajo) = self.region;
        let fila = self.cursor.1;
        if fila < arriba || fila > abajo {
            return;
        }
        let n = n.min(abajo + 1 - fila);
        let columnas = self.columnas;
        self.celdas.copy_within(
            (fila + n) * columnas..(abajo + 1) * columnas,
            fila * columnas,
        );
        let blanco = self.celda_borrada();
        self.celdas[(abajo + 1 - n) * columnas..(abajo + 1) * columnas].fill(blanco);
        self.mover_a_columna(0);
    }

    /// Borra `n` caracteres desde el cursor sin mover el resto de la línea.
    pub fn borrar_caracteres(&mut self, n: usize) {
        let (columna, fila) = self.limitar(self.cursor);
        let base = fila * self.columnas;
        let fin = (columna + n).min(self.columnas);
        let blanco = self.celda_borrada();
        self.celdas[base + columna..base + fin].fill(blanco);
    }

    /// Elimina `n` caracteres desde el cursor; el resto de la línea se corre a la izquierda.
    pub fn eliminar_caracteres(&mut self, n: usize) {
        let (columna, fila) = self.limitar(self.cursor);
        let n = n.min(self.columnas - columna);
        let blanco = self.celda_borrada();
        let linea = &mut self.celdas[fila * self.columnas..(fila + 1) * self.columnas];
        linea.copy_within(columna + n.., columna);
        linea[self.columnas - n..].fill(blanco);
    }

    /// Inserta `n` espacios en el cursor; el resto de la línea se corre a la derecha.
    pub fn insertar_blancos(&mut self, n: usize) {
        let (columna, fila) = self.limitar(self.cursor);
        let n = n.min(self.columnas - columna);
        let blanco = self.celda_borrada();
        let linea = &mut self.celdas[fila * self.columnas..(fila + 1) * self.columnas];
        linea.copy_within(columna..self.columnas - n, columna + n);
        linea[columna..columna + n].fill(blanco);
    }

    /// Vuelve al estado inicial (`ESC c`).
    pub fn reiniciar(&mut self) {
        self.restablecer_modos();
        self.celdas.fill(Celda::VACIA);
        self.cursor = (0, 0);
    }

    /// Quita los modos que activó un programa, sin borrar el texto ni el historial.
    pub fn restablecer_modos(&mut self) {
        self.salir_alterna();
        self.cursor_visible = true;
        self.estilo_actual = Estilo::default();
        self.seleccion = None;
        self.region = (0, self.filas - 1);
        self.pegado_con_corchetes = false;
        self.teclas_cursor_aplicacion = false;
        self.autoajuste = true;
        self.juego_graficos = false;
        self.modo_raton = ModoRaton::Ninguno;
        self.raton_sgr = false;
        self.reportar_foco = false;
        self.forma_cursor_app = None;
        self.parpadeo_app = None;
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

    // --- Hipervínculos (OSC 8) ---

    /// Lo que se escriba desde ahora pertenece al enlace `direccion`; vacía termina el enlace.
    pub fn fijar_enlace(&mut self, direccion: &str) {
        const MAXIMO: usize = 30_000;
        let direccion: String = direccion
            .chars()
            .filter(|c| !c.is_control())
            .take(2048)
            .collect();
        if direccion.is_empty() {
            self.estilo_actual.enlace = 0;
            return;
        }
        if let Some(&id) = self.id_de_enlace.get(direccion.as_str()) {
            self.estilo_actual.enlace = id;
            return;
        }
        if self.enlaces.len() >= MAXIMO && self.enlaces_libres.is_empty() {
            if self.enlaces_por_ignorar > 0 {
                self.enlaces_por_ignorar -= 1;
            } else {
                self.liberar_enlaces();
                // Recorrer el historial cuesta: si no dejó sitio, no se repite con cada enlace.
                self.enlaces_por_ignorar = MAXIMO / 10;
            }
        }
        let direccion: Arc<str> = direccion.into();
        let id = if let Some(id) = self.enlaces_libres.pop() {
            self.enlaces[usize::from(id) - 1] = Arc::clone(&direccion);
            id
        } else if self.enlaces.len() < MAXIMO {
            self.enlaces.push(Arc::clone(&direccion));
            self.enlaces.len() as u16
        } else {
            self.estilo_actual.enlace = 0;
            return;
        };
        self.id_de_enlace.insert(direccion, id);
        self.estilo_actual.enlace = id;
    }

    /// Recupera los identificadores que ninguna celda usa.
    fn liberar_enlaces(&mut self) {
        let mut en_uso = vec![false; self.enlaces.len() + 1];
        let guardada = self.principal_guardada.iter().flat_map(|p| &p.celdas);
        for celda in self
            .historial
            .iter()
            .flatten()
            .chain(&self.celdas)
            .chain(guardada)
        {
            en_uso[usize::from(celda.estilo.enlace)] = true;
        }
        self.id_de_enlace.retain(|_, id| en_uso[usize::from(*id)]);
        self.enlaces_libres = (1..=self.enlaces.len() as u16)
            .filter(|id| !en_uso[usize::from(*id)])
            .collect();
        let vacio: Arc<str> = "".into();
        for &id in &self.enlaces_libres {
            self.enlaces[usize::from(id) - 1] = Arc::clone(&vacio);
        }
    }

    /// Dirección de un enlace de celda, si el identificador es válido.
    pub fn direccion_de_enlace(&self, id: u16) -> Option<&str> {
        let posicion = usize::from(id).checked_sub(1)?;
        self.enlaces.get(posicion).map(|d| &**d)
    }

    // --- Marcas de prompt (OSC 133) ---

    fn fila_absoluta_del_cursor(&self) -> usize {
        self.historial.len() + self.cursor.1
    }

    /// `A`: empieza un prompt.
    pub fn marcar_inicio_de_prompt(&mut self) {
        if self.en_alterna() {
            return;
        }
        let inicio = self.fila_absoluta_del_cursor();
        if self.marcas.last().is_some_and(|m| m.inicio == inicio) {
            return;
        }
        self.marcas.push(Marca {
            inicio,
            comando: None,
            salida: None,
            codigo: None,
        });
        // Se conservan solo las del historial que aún existe, más un margen.
        if self.marcas.len() > 5000 {
            self.marcas.remove(0);
        }
    }

    /// `B`: termina el prompt; lo que sigue lo escribe el usuario.
    pub fn marcar_fin_de_prompt(&mut self) {
        let linea = self.fila_absoluta_del_cursor();
        if !self.en_alterna()
            && let Some(m) = self.marcas.last_mut()
            && m.comando.is_none()
        {
            m.comando = Some(linea);
        }
    }

    /// `C`: empieza la salida del comando.
    pub fn marcar_inicio_de_salida(&mut self) {
        let linea = self.fila_absoluta_del_cursor();
        if !self.en_alterna()
            && let Some(m) = self.marcas.last_mut()
        {
            m.salida = Some(linea);
        }
    }

    /// `D`: terminó el comando, con su código de salida si se informa.
    pub fn marcar_fin_de_comando(&mut self, codigo: Option<i32>) {
        if !self.en_alterna()
            && let Some(m) = self.marcas.last_mut()
            && m.codigo.is_none()
        {
            m.codigo = codigo;
        }
    }

    /// La marca del comando que se escribe en la fila visible indicada. Un prompt puede ocupar varias
    /// líneas (Starship empieza con una en blanco): cuenta la última.
    pub fn marca_en_fila_visible(&self, fila: usize) -> Option<Marca> {
        if self.en_alterna() {
            return None;
        }
        let absoluta = self.linea_absoluta(fila);
        self.marcas
            .iter()
            .rev()
            .find(|m| m.comando.unwrap_or(m.inicio) == absoluta)
            .copied()
    }

    /// Lleva el prompt anterior (o el siguiente) a la primera fila de la vista.
    /// Pasado el último, vuelve a la pantalla en vivo.
    pub fn saltar_marca(&mut self, adelante: bool) {
        if self.en_alterna() {
            return;
        }
        let arriba = self.historial.len() - self.desplazamiento;
        let destino = if adelante {
            self.marcas.iter().map(|m| m.inicio).find(|&l| l > arriba)
        } else {
            self.marcas
                .iter()
                .rev()
                .map(|m| m.inicio)
                .find(|&l| l < arriba)
        };
        match destino {
            // Un prompt que ya está en la pantalla en vivo no puede quedar arriba del todo.
            Some(linea) if adelante && linea >= self.historial.len() => self.ir_al_final(),
            Some(linea) => {
                let desplazamiento = self.historial.len() as isize - linea as isize;
                self.desplazamiento =
                    desplazamiento.clamp(0, self.historial.len() as isize) as usize;
            }
            None if adelante => self.ir_al_final(),
            None => {}
        }
    }

    /// Selecciona la salida del último comando que tuvo alguna; devuelve si encontró una.
    pub fn seleccionar_ultima_salida(&mut self) -> bool {
        if self.en_alterna() {
            return false;
        }
        let fin_pantalla = self.fila_absoluta_del_cursor();
        for (i, m) in self.marcas.iter().enumerate().rev() {
            let desde = match (m.salida, m.comando) {
                (Some(s), _) => s,
                (None, Some(c)) => {
                    let mut f = c;
                    while self.fila_envuelta(f) {
                        f += 1;
                    }
                    f + 1
                }
                _ => continue,
            };
            let mut hasta = self.marcas.get(i + 1).map_or(fin_pantalla, |n| n.inicio);
            let en_blanco = |g: &Self, l: usize| {
                g.linea(l)
                    .is_none_or(|celdas| celdas.iter().all(|c| c.caracter == ' '))
            };
            while hasta > desde && en_blanco(self, hasta - 1) {
                hasta -= 1;
            }
            if hasta > desde {
                self.seleccion = Some(Seleccion {
                    ancla: (0, desde),
                    extremo: (self.columnas.saturating_sub(1), hasta - 1),
                });
                return true;
            }
        }
        false
    }

    /// La fila absoluta continúa en la siguiente porque el texto se partió por el ancho.
    pub fn fila_envuelta(&self, absoluta: usize) -> bool {
        self.linea(absoluta)
            .and_then(|l| l.last())
            .is_some_and(|c| c.estilo.tiene(atributo::ENVUELTA))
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
        let columna = columna.min(self.columnas.saturating_sub(1));
        let (mut izquierda, mut derecha) = (columna, columna);
        if linea
            .get(columna)
            .is_some_and(|c| es_de_palabra(c.caracter))
        {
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
        let mut texto = String::new();
        for absoluta in l0..=l1 {
            let celdas = self.linea(absoluta).unwrap_or(&[]);
            let desde = if absoluta == l0 { c0 } else { 0 };
            let hasta = if absoluta == l1 { c1 + 1 } else { celdas.len() };
            let hasta = hasta.min(celdas.len());
            let parte: String = celdas
                .get(desde..hasta)
                .unwrap_or(&[])
                .iter()
                .map(|celda| celda.caracter)
                .filter(|&c| c != CONTINUACION)
                .collect();
            // Una fila partida por el ancho se une con la siguiente, sin salto ni recorte.
            if absoluta < l1 && self.fila_envuelta(absoluta) {
                texto.push_str(&parte);
            } else {
                texto.push_str(parte.trim_end());
                if absoluta < l1 {
                    texto.push('\n');
                }
            }
        }
        (!texto.is_empty()).then_some(texto)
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
    fn al_copiar_una_linea_partida_por_el_ancho_no_se_inserta_un_salto() {
        let mut g = Grilla::nueva(10, 5);
        escribir(&mut g, "abcdefghijklmnopqrstuvwxy\nsegunda");
        g.seleccion = Some(Seleccion {
            ancla: (0, g.lineas_historial()),
            extremo: (9, g.lineas_historial() + 3),
        });
        assert_eq!(
            g.texto_seleccionado().unwrap(),
            "abcdefghijklmnopqrstuvwxy\nsegunda"
        );
    }

    #[test]
    fn el_reflujo_une_y_parte_las_lineas_al_cambiar_el_ancho() {
        let mut g = Grilla::nueva(10, 4);
        escribir(&mut g, "abcdefghijklmnopqrstuvwxy");
        assert_eq!(g.cursor, (5, 2));
        g.redimensionar(5, 4);
        assert_eq!(g.lineas_historial(), 1, "la primera fila pasa al historial");
        assert_eq!(texto_fila(&g, 0), "fghij");
        assert_eq!(texto_fila(&g, 3), "uvwxy");
        // La última fila quedó llena: el cursor espera sobre su última columna.
        assert_eq!((g.cursor, g.columna_logica()), ((4, 3), 5));
        g.redimensionar(10, 4);
        assert_eq!(g.lineas_historial(), 0);
        assert_eq!(texto_fila(&g, 0), "abcdefghij");
        assert_eq!(texto_fila(&g, 1), "klmnopqrst");
        assert_eq!(texto_fila(&g, 2).trim_end(), "uvwxy");
        assert_eq!(g.cursor, (5, 2));
    }

    #[test]
    fn el_reflujo_no_une_lineas_que_terminaron_con_salto() {
        let mut g = Grilla::nueva(10, 4);
        escribir(&mut g, "hola\nmundo");
        g.redimensionar(20, 4);
        assert_eq!(texto_fila(&g, 0).trim_end(), "hola");
        assert_eq!(texto_fila(&g, 1).trim_end(), "mundo");
        assert_eq!(g.cursor, (5, 1));
        g.redimensionar(3, 6);
        assert_eq!(texto_fila(&g, 0), "hol");
        assert_eq!(texto_fila(&g, 1).trim_end(), "a");
        assert_eq!(texto_fila(&g, 2), "mun");
    }

    #[test]
    fn el_reflujo_no_parte_un_caracter_ancho() {
        let mut g = Grilla::nueva(6, 3);
        escribir(&mut g, "ab介cd");
        g.redimensionar(3, 4);
        let fila = |f| {
            (0..3)
                .map(|c| g.celda_visible(c, f).caracter)
                .collect::<String>()
        };
        assert_eq!(fila(0), "ab ");
        assert_eq!(&fila(1)[..3], "介");
    }

    #[test]
    fn busca_en_el_historial_y_la_pantalla() {
        let mut g = Grilla::con_limite(10, 3, 100);
        escribir(&mut g, "uno\nDos y dos\ntres\ncuatro dos");
        let sin = g.buscar("dos", false);
        assert_eq!(sin.len(), 3);
        assert_eq!((sin[0].columna, sin[0].largo), (0, 3));
        assert_eq!(g.buscar("dos", true).len(), 2, "distingue mayúsculas");
        assert_eq!(g.buscar("Dos", true).len(), 1);
        assert!(g.buscar("", false).is_empty());
        // La línea 0 ya está en el historial; mostrarla desplaza la vista hacia atrás.
        g.mostrar_linea(0);
        assert!(g.desplazamiento() > 0);
        assert!(g.fila_visible_de(0).is_some());
    }

    #[test]
    fn con_demasiadas_coincidencias_quedan_las_recientes_en_orden() {
        let mut g = Grilla::nueva(10, 3);
        escribir(&mut g, &"a a\n".repeat(MAX_COINCIDENCIAS));
        let c = g.buscar("a", false);
        assert_eq!(c.len(), MAX_COINCIDENCIAS);
        assert_eq!(c.last().unwrap().linea, MAX_COINCIDENCIAS - 1);
        assert!(
            c.windows(2)
                .all(|p| (p[0].linea, p[0].columna) < (p[1].linea, p[1].columna))
        );
    }

    #[test]
    fn al_llenar_la_linea_el_cursor_espera_en_la_ultima_columna() {
        let mut g = Grilla::nueva(5, 3);
        escribir(&mut g, "abcde");
        assert_eq!(g.cursor, (4, 0));
        // Retroceder y escribir corrige la penúltima, sin saltar de línea.
        g.mover_a_columna(3);
        escribir(&mut g, "X");
        assert_eq!((texto_fila(&g, 0).as_str(), g.cursor), ("abcXe", (4, 0)));
        escribir(&mut g, "Yz");
        assert_eq!(texto_fila(&g, 0), "abcXY");
        assert_eq!((texto_fila(&g, 1).as_str(), g.cursor), ("z", (1, 1)));
    }

    #[test]
    fn el_salto_pendiente_sobrevive_al_cambio_de_tamano() {
        for (columnas, filas) in [(5, 4), (8, 3)] {
            let mut g = Grilla::nueva(5, 3);
            escribir(&mut g, "abcde");
            g.redimensionar(columnas, filas);
            escribir(&mut g, "f");
            let todo = texto_fila(&g, 0) + &texto_fila(&g, 1);
            assert_eq!(todo, "abcdef", "{columnas}×{filas}");
        }
    }

    #[test]
    fn los_enlaces_que_ya_no_se_ven_dejan_sitio_a_los_nuevos() {
        let mut g = Grilla::con_limite(5, 2, 10);
        for n in 0..70_000 {
            g.fijar_enlace(&format!("https://ejemplo.com/{n}"));
            escribir(&mut g, "x\n");
        }
        let id = g.celda(0, 0).estilo.enlace;
        assert_eq!(g.direccion_de_enlace(id), Some("https://ejemplo.com/69999"));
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
    fn al_cambiar_el_ancho_se_reparte_y_se_vuelve_a_unir() {
        let mut g = Grilla::nueva(6, 2);
        escribir(&mut g, "abcdef");
        g.redimensionar(3, 2);
        assert_eq!(texto_fila(&g, 0), "abc");
        assert_eq!(texto_fila(&g, 1), "def");
        g.redimensionar(8, 2);
        assert_eq!(texto_fila(&g, 0).trim_end(), "abcdef");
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

    #[test]
    fn la_pantalla_alterna_conserva_y_restaura_la_principal() {
        let mut g = Grilla::nueva(6, 2);
        escribir(&mut g, "hola");
        g.entrar_alterna();
        assert!(g.en_alterna());
        assert_eq!(texto_fila(&g, 0), "");
        escribir(&mut g, "vim");
        g.salir_alterna();
        assert!(!g.en_alterna());
        assert_eq!(texto_fila(&g, 0), "hola");
        assert_eq!(g.cursor, (4, 0));
    }

    #[test]
    fn la_pantalla_alterna_no_llena_el_historial() {
        let mut g = Grilla::nueva(5, 2);
        g.entrar_alterna();
        escribir(&mut g, "a\nb\nc\nd");
        assert_eq!(g.lineas_historial(), 0);
    }

    #[test]
    fn la_region_de_desplazamiento_solo_mueve_sus_filas() {
        let mut g = Grilla::nueva(4, 4);
        escribir(&mut g, "a\nb\nc\nd");
        g.establecer_region(2, 3);
        g.mover_a(0, 2);
        g.salto_linea();
        assert_eq!(texto_fila(&g, 0), "a");
        assert_eq!(texto_fila(&g, 1), "c");
        assert_eq!(texto_fila(&g, 2), "");
        assert_eq!(texto_fila(&g, 3), "d");
        assert_eq!(g.lineas_historial(), 0);
    }

    #[test]
    fn insertar_y_eliminar_lineas_respetan_la_region() {
        let mut g = Grilla::nueva(4, 4);
        escribir(&mut g, "a\nb\nc\nd");
        g.establecer_region(1, 3);
        g.mover_a(0, 1);
        g.insertar_lineas(1);
        assert_eq!(texto_fila(&g, 1), "");
        assert_eq!(texto_fila(&g, 2), "b");
        assert_eq!(texto_fila(&g, 3), "d");
        g.eliminar_lineas(1);
        assert_eq!(texto_fila(&g, 1), "b");
    }

    #[test]
    fn un_caracter_ancho_ocupa_dos_celdas() {
        let mut g = Grilla::nueva(6, 2);
        g.poner_caracter('漢');
        g.poner_caracter('a');
        assert_eq!(g.cursor, (3, 0));
        assert_eq!(g.celda(0, 0).caracter, '漢');
        assert_eq!(g.celda(1, 0).caracter, CONTINUACION);
        assert_eq!(g.celda(2, 0).caracter, 'a');
        assert_eq!(g.ancho_visible(0, 0), 2);
        assert_eq!(g.ancho_visible(2, 0), 1);
    }

    #[test]
    fn un_caracter_ancho_que_no_cabe_pasa_a_la_linea_siguiente() {
        let mut g = Grilla::nueva(3, 2);
        escribir(&mut g, "ab");
        g.poner_caracter('漢');
        assert_eq!(g.celda(0, 1).caracter, '漢');
        assert_eq!(g.cursor, (2, 1));
    }

    #[test]
    fn escribir_sobre_medio_caracter_ancho_no_lo_deja_partido() {
        let mut g = Grilla::nueva(6, 2);
        g.poner_caracter('漢');
        g.mover_a(1, 0);
        g.poner_caracter('x');
        assert_eq!(g.celda(0, 0).caracter, ' ');
        assert_eq!(g.celda(1, 0).caracter, 'x');
    }

    #[test]
    fn los_caracteres_de_ancho_cero_se_ignoran() {
        let mut g = Grilla::nueva(6, 2);
        g.poner_caracter('e');
        g.poner_caracter('\u{301}');
        assert_eq!(g.cursor, (1, 0));
    }

    #[test]
    fn el_texto_copiado_no_incluye_las_celdas_de_continuacion() {
        let mut g = Grilla::nueva(6, 2);
        g.poner_caracter('漢');
        g.poner_caracter('字');
        g.seleccionar_linea(0);
        assert_eq!(g.texto_seleccionado().as_deref(), Some("漢字"));
    }

    #[test]
    fn borrar_usa_el_fondo_actual() {
        let mut g = Grilla::nueva(4, 2);
        g.estilo_actual.fondo = Color::Indexado(4);
        g.borrar_en_linea(2);
        assert_eq!(g.celda(0, 0).estilo.fondo, Color::Indexado(4));
        assert_eq!(g.celda(0, 0).caracter, ' ');
    }

    #[test]
    fn sin_autoajuste_el_texto_se_queda_en_la_ultima_columna() {
        let mut g = Grilla::nueva(3, 2);
        g.autoajuste = false;
        escribir(&mut g, "abcde");
        assert_eq!(texto_fila(&g, 0), "abe");
        assert_eq!(texto_fila(&g, 1), "");
    }

    #[test]
    fn el_juego_de_lineas_traduce_los_caracteres() {
        let mut g = Grilla::nueva(4, 2);
        g.juego_graficos = true;
        escribir(&mut g, "lqk");
        assert_eq!(texto_fila(&g, 0), "┌─┐");
    }

    #[test]
    fn borrar_el_historial_no_toca_la_pantalla() {
        let mut g = Grilla::nueva(5, 2);
        escribir(&mut g, "a\nb\nc");
        assert_eq!(g.lineas_historial(), 1);
        g.borrar_pantalla(3);
        assert_eq!(g.lineas_historial(), 0);
        assert_eq!(texto_fila(&g, 0), "b");
        assert_eq!(texto_fila(&g, 1), "c");
    }

    #[test]
    fn el_historial_no_guarda_celdas_vacias_y_se_puede_seleccionar() {
        let mut g = Grilla::nueva(10, 2);
        escribir(&mut g, "a\n\n\nb");
        assert_eq!(g.lineas_historial(), 2);
        g.ir_al_final();
        g.desplazar_vista(2);
        // Doble clic sobre una línea de historial vacía no debe fallar.
        g.seleccionar_palabra(5, 1);
        g.seleccionar_linea(0);
        assert_eq!(g.texto_seleccionado().as_deref(), Some("a"));
    }

    #[test]
    fn achicar_en_pantalla_alterna_conserva_la_principal() {
        let mut g = Grilla::nueva(6, 8);
        escribir(&mut g, "f1\nf2\nf3\nf4\nf5\nf6\nf7\nf8");
        g.entrar_alterna();
        g.redimensionar(6, 3);
        g.salir_alterna();
        assert_eq!(texto_fila(&g, 2), "f8");
        assert_eq!(g.cursor.1, 2);
        assert_eq!(g.lineas_historial(), 5);
    }

    #[test]
    fn redimensionar_en_pantalla_alterna_recorta_sin_tocar_el_historial() {
        let mut g = Grilla::nueva(5, 4);
        escribir(&mut g, "x");
        g.entrar_alterna();
        escribir(&mut g, "a\nb\nc\nd");
        g.redimensionar(5, 2);
        assert_eq!(g.lineas_historial(), 0);
        g.salir_alterna();
        assert_eq!(texto_fila(&g, 0), "x");
    }
}
