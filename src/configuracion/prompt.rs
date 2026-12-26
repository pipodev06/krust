//! Prompt propio: lo que se elige en Ajustes, traducido a un archivo de Starship que solo usan los
//! terminales de Krust. El `starship.toml` del usuario no se toca.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use toml::{Table, Value};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum EstiloPrompt {
    /// Texto de color, sin fondo.
    #[default]
    Simple,
    /// Cada dato en una cápsula de color.
    Capsulas,
    /// Bloques de color unidos por flechas.
    Flechas,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Dato {
    Usuario,
    Equipo,
    Carpeta,
    Rama,
    Cambios,
    Lenguajes,
    Duracion,
    Bateria,
    Hora,
}

/// Módulo de Starship e icono. Los iconos de Starship son emojis de color y Krust no los tiene.
type Modulo = (&'static str, &'static str);

/// Lenguajes que se anuncian con su versión en la carpeta de un proyecto suyo. Los íconos son los que
/// se distinguen con letra pequeña.
const LENGUAJES: [Modulo; 8] = [
    ("rust", "\u{f1617}"),
    ("nodejs", "\u{e60c}"),
    ("python", "\u{e235}"),
    ("golang", "\u{f07d3}"),
    ("java", "\u{e738}"),
    ("php", "\u{e608}"),
    ("dotnet", "\u{f0aae}"),
    ("ruby", "\u{e791}"),
];

/// Cómo se escribe el nombre de uno de `LENGUAJES`.
fn nombre_de_lenguaje(modulo: &str) -> &str {
    match modulo {
        "nodejs" => "node",
        "golang" => "go",
        "dotnet" => ".net",
        otro => otro,
    }
}

impl Dato {
    pub const TODOS: [Dato; 9] = [
        Dato::Usuario,
        Dato::Equipo,
        Dato::Carpeta,
        Dato::Rama,
        Dato::Cambios,
        Dato::Lenguajes,
        Dato::Duracion,
        Dato::Bateria,
        Dato::Hora,
    ];

    pub fn nombre(self) -> &'static str {
        match self {
            Dato::Usuario => "Usuario",
            Dato::Equipo => "Equipo",
            Dato::Carpeta => "Carpeta",
            Dato::Rama => "Rama de Git",
            Dato::Cambios => "Cambios de Git",
            Dato::Lenguajes => "Lenguaje y versión",
            Dato::Duracion => "Duración",
            Dato::Bateria => "Batería",
            Dato::Hora => "Hora",
        }
    }

    pub fn ejemplo(self) -> &'static str {
        match self {
            Dato::Usuario => "ana",
            Dato::Equipo => "laptop",
            Dato::Carpeta => "~/proyecto",
            Dato::Rama => "\u{f418} main",
            Dato::Cambios => "!2 ?1",
            Dato::Lenguajes => "\u{f1617} v1.92",
            Dato::Duracion => "3s",
            Dato::Bateria => "80%",
            Dato::Hora => "14:05",
        }
    }

    /// Tiene algo que mostrar en cualquier carpeta.
    pub fn siempre_sale(self) -> bool {
        matches!(
            self,
            Dato::Usuario | Dato::Equipo | Dato::Carpeta | Dato::Hora
        )
    }

    fn color(self) -> &'static str {
        match self {
            Dato::Usuario => "#f0a84a",
            Dato::Equipo => "#4cc38a",
            Dato::Carpeta => "#7d97ff",
            Dato::Rama => "#c792ea",
            Dato::Cambios => "#f2707c",
            Dato::Lenguajes => "#4fd1d9",
            Dato::Duracion => "#f0a84a",
            Dato::Bateria => "#4cc38a",
            Dato::Hora => "#9aa5b8",
        }
    }

    /// Módulos de Starship que lo muestran y las variables de su texto.
    fn modulos(self) -> (&'static [Modulo], &'static str) {
        match self {
            Dato::Usuario => (&[("username", "")], "$user"),
            Dato::Equipo => (&[("hostname", "")], "$hostname"),
            Dato::Carpeta => (&[("directory", "")], "$path( $read_only)"),
            Dato::Rama => (&[("git_branch", "\u{f418}")], "$symbol$branch"),
            Dato::Cambios => (&[("git_status", "")], "$all_status$ahead_behind"),
            Dato::Lenguajes => (&LENGUAJES, "$symbol($version)"),
            Dato::Duracion => (&[("cmd_duration", "")], "$duration"),
            Dato::Bateria => (&[("battery", "")], "$percentage"),
            Dato::Hora => (&[("time", "")], "$time"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct Pieza {
    pub dato: Dato,
    pub visible: bool,
    /// `#rrggbb`.
    pub color: String,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Prompt {
    /// Usa este prompt en vez del `starship.toml` del usuario.
    pub activo: bool,
    pub estilo: EstiloPrompt,
    /// Deja una línea en blanco antes de cada prompt.
    pub linea_en_blanco: bool,
    /// El comando se escribe debajo de los datos.
    pub dos_lineas: bool,
    /// Junto al ícono del lenguaje va su nombre: «node v24.1.0».
    pub nombre_del_lenguaje: bool,
    /// Lo que va antes del comando.
    pub simbolo: String,
    pub color_simbolo: String,
    /// En el orden en que se muestran.
    pub piezas: Vec<Pieza>,
}

impl Default for Prompt {
    fn default() -> Self {
        Self {
            activo: false,
            estilo: EstiloPrompt::Simple,
            linea_en_blanco: false,
            dos_lineas: false,
            nombre_del_lenguaje: false,
            simbolo: "❯".to_owned(),
            color_simbolo: "#4cc38a".to_owned(),
            piezas: Dato::TODOS
                .into_iter()
                .map(|dato| Pieza {
                    dato,
                    visible: matches!(
                        dato,
                        Dato::Carpeta | Dato::Rama | Dato::Cambios | Dato::Duracion
                    ),
                    color: dato.color().to_owned(),
                })
                .collect(),
        }
    }
}

/// Letras máximas del símbolo.
pub const LARGO_DEL_SIMBOLO: usize = 8;

/// Blanco o negro, el que mejor se lee sobre ese color.
pub fn contraste(color: &str) -> &'static str {
    let canal = |desde: usize| {
        let texto = color.get(desde..desde + 2).unwrap_or("00");
        f32::from(u8::from_str_radix(texto, 16).unwrap_or(0)) / 255.0
    };
    let lineal = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let luz = 0.2126 * lineal(canal(1)) + 0.7152 * lineal(canal(3)) + 0.0722 * lineal(canal(5));
    // Donde ambos contrastan igual.
    if luz > 0.179 { "#000000" } else { "#ffffff" }
}

/// Lo que en un formato de Starship tiene significado propio va con barra delante.
fn literal(texto: &str) -> String {
    let mut salida = String::new();
    for letra in texto.chars().filter(|c| !c.is_control()) {
        if matches!(letra, '[' | ']' | '(' | ')' | '$' | '\\') {
            salida.push('\\');
        }
        salida.push(letra);
    }
    salida
}

fn tabla(pares: impl IntoIterator<Item = (&'static str, Value)>) -> Table {
    pares.into_iter().map(|(c, v)| (c.to_owned(), v)).collect()
}

impl Prompt {
    /// Deja cada dato una sola vez y agrega los que falten: el archivo se puede editar a mano.
    pub fn completar(&mut self) {
        let mut vistos = Vec::new();
        self.piezas.retain(|p| {
            let nueva = !vistos.contains(&p.dato);
            vistos.push(p.dato);
            nueva
        });
        for pieza in Self::default().piezas {
            if !vistos.contains(&pieza.dato) {
                self.piezas.push(Pieza {
                    visible: false,
                    ..pieza
                });
            }
        }
        self.simbolo = self
            .simbolo
            .chars()
            .filter(|c| !c.is_control())
            .take(LARGO_DEL_SIMBOLO)
            .collect();
    }

    pub fn visibles(&self) -> impl Iterator<Item = &Pieza> {
        self.piezas.iter().filter(|p| p.visible)
    }

    fn formato_de(&self, pieza: &Pieza, texto: &str) -> String {
        let color = &pieza.color;
        let letra = contraste(color);
        let formato = match self.estilo {
            EstiloPrompt::Simple => format!("[{texto}](bold {color}) "),
            EstiloPrompt::Capsulas => {
                format!("[\u{e0b6}]({color})[{texto}](bg:{color} fg:{letra})[\u{e0b4}]({color}) ")
            }
            // Al principio no hay nada con qué unirse.
            EstiloPrompt::Flechas
                if pieza.dato.siempre_sale()
                    && self.visibles().next().is_some_and(|p| p.dato == pieza.dato) =>
            {
                format!("[ {texto} ](bg:{color} fg:{letra})")
            }
            EstiloPrompt::Flechas => {
                format!("[\u{e0b0}](fg:prev_bg bg:{color})[ {texto} ](bg:{color} fg:{letra})")
            }
        };
        // Entre paréntesis solo se muestra si hay algo que mostrar: sin cambios, Git no ocupa nada.
        if pieza.dato == Dato::Cambios {
            format!("({formato})")
        } else {
            formato
        }
    }

    /// El archivo de Starship equivalente.
    pub fn a_starship(&self) -> Result<String, String> {
        let mut raiz = Table::new();
        let mut formato = String::new();
        let flechas = self.estilo == EstiloPrompt::Flechas;
        if flechas
            && let Some(primera) = self.visibles().next()
            && !primera.dato.siempre_sale()
        {
            // Si falta el primer dato, la flecha del segundo necesita un color del que salir.
            formato.push_str(&format!("[ ](bg:{})", primera.color));
        }
        for pieza in self.visibles() {
            let (modulos, texto) = pieza.dato.modulos();
            for (modulo, icono) in modulos {
                formato.push_str(&format!("${modulo}"));
                let mut opciones = tabla([("format", Value::from(self.formato_de(pieza, texto)))]);
                if !icono.is_empty() {
                    let mut simbolo = format!("{icono} ");
                    if self.nombre_del_lenguaje && pieza.dato == Dato::Lenguajes {
                        simbolo.push_str(nombre_de_lenguaje(modulo));
                        simbolo.push(' ');
                    }
                    opciones.extend(tabla([("symbol", simbolo.into())]));
                }
                match pieza.dato {
                    Dato::Usuario => opciones.extend(tabla([("show_always", true.into())])),
                    Dato::Equipo => opciones.extend(tabla([("ssh_only", false.into())])),
                    Dato::Carpeta => opciones.extend(tabla([("read_only", "\u{f023}".into())])),
                    Dato::Hora => opciones.extend(tabla([
                        ("disabled", false.into()),
                        ("time_format", "%H:%M".into()),
                    ])),
                    Dato::Bateria => {
                        let siempre = tabla([("threshold", 100.into())]);
                        opciones.extend(tabla([(
                            "display",
                            Value::Array(vec![Value::Table(siempre)]),
                        )]));
                    }
                    Dato::Rama | Dato::Cambios | Dato::Lenguajes | Dato::Duracion => {}
                }
                raiz.insert((*modulo).to_owned(), Value::Table(opciones));
            }
        }
        if flechas && self.visibles().next().is_some() {
            formato.push_str("[\u{e0b0}](fg:prev_bg) ");
        }
        if self.dos_lineas && self.visibles().next().is_some() {
            formato.push('\n');
        }
        formato.push_str("$character");
        let simbolo = literal(&self.simbolo);
        raiz.insert(
            "character".to_owned(),
            Value::Table(tabla([
                (
                    "success_symbol",
                    format!("[{simbolo}](bold {})", self.color_simbolo).into(),
                ),
                ("error_symbol", format!("[{simbolo}](bold red)").into()),
            ])),
        );
        // Con los 30 ms de fábrica, Starship escribe una advertencia si el disco está ocupado.
        raiz.insert("scan_timeout".to_owned(), 200.into());
        raiz.insert("add_newline".to_owned(), self.linea_en_blanco.into());
        raiz.insert("format".to_owned(), formato.into());
        let cuerpo =
            toml::to_string(&raiz).map_err(|e| format!("No se pudo crear el prompt: {e}"))?;
        Ok(format!(
            "# Lo escribe Krust con lo elegido en Ajustes: tus cambios aquí se pierden.\n\n{cuerpo}"
        ))
    }

    /// Archivo que leen los terminales de Krust, junto a `config.toml`.
    pub fn ruta() -> Option<PathBuf> {
        Some(super::Configuracion::ruta()?.with_file_name("prompt.toml"))
    }

    /// Escribe el archivo si está en uso y cambió. Starship lo lee en cada prompt.
    pub fn escribir(&self) -> Result<(), String> {
        if !self.activo {
            return Ok(());
        }
        let ruta = Self::ruta().ok_or("No se encontró la carpeta de configuración.")?;
        let texto = self.a_starship()?;
        if std::fs::read_to_string(&ruta).is_ok_and(|actual| actual == texto) {
            return Ok(());
        }
        std::fs::write(&ruta, texto).map_err(|e| format!("No se pudo guardar el prompt: {e}"))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn leer(prompt: &Prompt) -> Table {
        prompt.a_starship().unwrap().parse().unwrap()
    }

    #[test]
    fn el_archivo_sigue_el_orden_y_solo_lleva_lo_visible() {
        let mut prompt = Prompt::default();
        prompt.piezas.reverse();
        let archivo = leer(&prompt);
        assert_eq!(
            archivo["format"].as_str().unwrap(),
            "$cmd_duration$git_status$git_branch$directory$character"
        );
        assert_eq!(archivo["add_newline"].as_bool(), Some(false));
        assert!(!archivo.contains_key("time"));
    }

    #[test]
    fn el_simbolo_no_se_interpreta_como_formato() {
        let prompt = Prompt {
            simbolo: "$(x)[\"\\".to_owned(),
            ..Prompt::default()
        };
        assert_eq!(
            leer(&prompt)["character"]["error_symbol"].as_str().unwrap(),
            "[\\$\\(x\\)\\[\"\\\\](bold red)"
        );
    }

    #[test]
    fn completar_quita_repetidos_y_agrega_ocultos_los_que_faltan() {
        let mut prompt = Prompt::default();
        let hora = prompt.piezas.pop().unwrap();
        prompt.piezas = vec![hora.clone(), hora];
        prompt.completar();
        assert_eq!(prompt.piezas.len(), Dato::TODOS.len());
        assert_eq!(prompt.piezas[0].dato, Dato::Hora);
        assert_eq!(prompt.visibles().count(), 0);
    }

    #[test]
    fn el_texto_contrasta_con_el_fondo() {
        assert_eq!(contraste("#7d97ff"), "#000000");
        assert_eq!(contraste("#1c2748"), "#ffffff");
    }
}
