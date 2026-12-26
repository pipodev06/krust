//! Colores de código del visor: comentarios, textos, números y palabras clave. No analiza cada
//! lenguaje, solo lo justo para leerlo mejor.

use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Clase {
    Comentario,
    Cadena,
    Numero,
    Clave,
}

/// Lo que quedó abierto al terminar una línea.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Estado {
    #[default]
    Nada,
    /// Dentro de un comentario de varias líneas.
    Comentario,
    /// Dentro del texto de varias líneas número `n` del idioma.
    Cadena(u8),
    /// Dentro de un texto literal de Rust, con esa cantidad de `#`.
    Literal(u8),
}

pub struct Idioma {
    /// Lo que empieza un comentario hasta el final de la línea.
    linea: &'static [&'static str],
    bloque: Option<(&'static str, &'static str)>,
    /// Comillas que se cierran en la misma línea.
    comillas: &'static str,
    /// Comillas que pueden seguir en la línea siguiente. Las más largas van primero.
    largas: &'static [&'static str],
    claves: &'static [&'static str],
    /// Las palabras clave valen también en mayúsculas.
    sin_mayusculas: bool,
    rust: bool,
}

const NADA: Idioma = Idioma {
    linea: &[],
    bloque: None,
    comillas: "",
    largas: &[],
    claves: &[],
    sin_mayusculas: false,
    rust: false,
};

const COMO_C: Idioma = Idioma {
    linea: &["//"],
    bloque: Some(("/*", "*/")),
    comillas: "\"'",
    ..NADA
};

const RUST: Idioma = Idioma {
    comillas: "",
    largas: &["\""],
    claves: &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
        "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move",
        "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait",
        "true", "type", "unsafe", "use", "where", "while",
    ],
    rust: true,
    ..COMO_C
};

const JAVASCRIPT: Idioma = Idioma {
    largas: &["`"],
    claves: &[
        "abstract",
        "as",
        "async",
        "await",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "default",
        "delete",
        "do",
        "else",
        "enum",
        "export",
        "extends",
        "false",
        "finally",
        "for",
        "from",
        "function",
        "if",
        "implements",
        "import",
        "in",
        "instanceof",
        "interface",
        "let",
        "new",
        "null",
        "of",
        "private",
        "public",
        "readonly",
        "return",
        "satisfies",
        "static",
        "super",
        "switch",
        "this",
        "throw",
        "true",
        "try",
        "type",
        "typeof",
        "undefined",
        "var",
        "void",
        "while",
        "yield",
    ],
    ..COMO_C
};

const PYTHON: Idioma = Idioma {
    linea: &["#"],
    comillas: "\"'",
    largas: &["\"\"\"", "'''"],
    claves: &[
        "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
        "elif", "else", "except", "False", "finally", "for", "from", "global", "if", "import",
        "in", "is", "lambda", "match", "None", "nonlocal", "not", "or", "pass", "raise", "return",
        "True", "try", "while", "with", "yield",
    ],
    ..NADA
};

const GO: Idioma = Idioma {
    largas: &["`"],
    claves: &[
        "break",
        "case",
        "chan",
        "const",
        "continue",
        "default",
        "defer",
        "else",
        "fallthrough",
        "false",
        "for",
        "func",
        "go",
        "goto",
        "if",
        "import",
        "interface",
        "map",
        "nil",
        "package",
        "range",
        "return",
        "select",
        "struct",
        "switch",
        "true",
        "type",
        "var",
    ],
    ..COMO_C
};

/// C, C++, C#, Java, Kotlin, Swift, Dart y PHP: comparten casi todas.
const FAMILIA_C: Idioma = Idioma {
    claves: &[
        "abstract",
        "auto",
        "bool",
        "boolean",
        "break",
        "byte",
        "case",
        "catch",
        "char",
        "class",
        "const",
        "constexpr",
        "continue",
        "default",
        "delete",
        "do",
        "double",
        "echo",
        "else",
        "enum",
        "extends",
        "extern",
        "false",
        "final",
        "finally",
        "float",
        "for",
        "foreach",
        "fun",
        "func",
        "function",
        "goto",
        "if",
        "implements",
        "import",
        "in",
        "int",
        "interface",
        "internal",
        "is",
        "let",
        "long",
        "namespace",
        "new",
        "null",
        "nullptr",
        "object",
        "override",
        "package",
        "private",
        "protected",
        "public",
        "return",
        "sealed",
        "short",
        "signed",
        "sizeof",
        "static",
        "string",
        "struct",
        "super",
        "switch",
        "template",
        "this",
        "throw",
        "throws",
        "true",
        "try",
        "typedef",
        "typename",
        "union",
        "unsigned",
        "using",
        "val",
        "var",
        "virtual",
        "void",
        "volatile",
        "when",
        "while",
    ],
    ..COMO_C
};

const SHELL: Idioma = Idioma {
    linea: &["#"],
    largas: &["\"", "'"],
    claves: &[
        "case", "do", "done", "elif", "else", "esac", "exit", "export", "fi", "for", "function",
        "if", "in", "local", "return", "set", "shift", "then", "until", "while",
    ],
    ..NADA
};

const POWERSHELL: Idioma = Idioma {
    linea: &["#"],
    bloque: Some(("<#", "#>")),
    comillas: "\"'",
    claves: &[
        "begin", "break", "catch", "continue", "do", "else", "elseif", "end", "exit", "finally",
        "for", "foreach", "function", "if", "in", "param", "process", "return", "switch", "throw",
        "try", "until", "while",
    ],
    sin_mayusculas: true,
    ..NADA
};

const DATOS: Idioma = Idioma {
    linea: &["#"],
    comillas: "\"'",
    largas: &["\"\"\"", "'''"],
    claves: &["true", "false", "null", "yes", "no"],
    ..NADA
};

const SQL: Idioma = Idioma {
    linea: &["--"],
    bloque: Some(("/*", "*/")),
    largas: &["'"],
    comillas: "\"",
    claves: &[
        "add",
        "all",
        "alter",
        "and",
        "as",
        "asc",
        "begin",
        "between",
        "by",
        "cascade",
        "case",
        "check",
        "column",
        "commit",
        "constraint",
        "create",
        "cross",
        "default",
        "delete",
        "desc",
        "distinct",
        "drop",
        "else",
        "end",
        "exists",
        "false",
        "foreign",
        "from",
        "function",
        "grant",
        "group",
        "having",
        "if",
        "in",
        "index",
        "inner",
        "insert",
        "into",
        "is",
        "join",
        "key",
        "left",
        "like",
        "limit",
        "not",
        "null",
        "on",
        "or",
        "order",
        "outer",
        "policy",
        "primary",
        "references",
        "returning",
        "returns",
        "right",
        "rollback",
        "select",
        "set",
        "table",
        "then",
        "to",
        "trigger",
        "true",
        "union",
        "unique",
        "update",
        "using",
        "values",
        "view",
        "when",
        "where",
        "with",
    ],
    sin_mayusculas: true,
    ..NADA
};

const MARCAS: Idioma = Idioma {
    bloque: Some(("<!--", "-->")),
    comillas: "\"",
    ..NADA
};

const CSS: Idioma = Idioma {
    linea: &[],
    ..COMO_C
};

const LUA: Idioma = Idioma {
    bloque: Some(("--[[", "]]")),
    linea: &["--"],
    comillas: "\"'",
    claves: &[
        "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if",
        "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
    ],
    ..NADA
};

const RUBY: Idioma = Idioma {
    linea: &["#"],
    comillas: "\"'",
    claves: &[
        "begin", "break", "case", "class", "def", "do", "else", "elsif", "end", "ensure", "false",
        "for", "if", "in", "module", "next", "nil", "not", "or", "require", "rescue", "return",
        "self", "super", "then", "true", "unless", "until", "when", "while", "yield",
    ],
    ..NADA
};

/// El idioma de un archivo por su extensión o, si no tiene, por su nombre, en minúsculas. También
/// vale el nombre que lleva un bloque de código en Markdown.
pub fn idioma_de(nombre: &str) -> Option<&'static Idioma> {
    Some(match nombre {
        "rs" | "rust" => &RUST,
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" | "json" | "jsonc"
        | "json5" | "javascript" | "typescript" => &JAVASCRIPT,
        "py" | "pyi" | "pyw" | "python" => &PYTHON,
        "go" => &GO,
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "cs" | "csharp" | "java" | "kt" | "kts"
        | "kotlin" | "swift" | "dart" | "php" | "scala" | "groovy" | "gradle" => &FAMILIA_C,
        "sh" | "bash" | "zsh" | "fish" | "shell" | "dockerfile" | "makefile" | "mk" => &SHELL,
        "ps1" | "psm1" | "psd1" | "powershell" | "pwsh" => &POWERSHELL,
        "toml" | "yaml" | "yml" | "ini" | "conf" | "cfg" | "properties" | "editorconfig"
        | "gitignore" | "gitattributes" | "gitconfig" => &DATOS,
        "sql" => &SQL,
        "html" | "htm" | "xml" | "svg" | "xaml" | "csproj" | "vue" | "svelte" | "astro" => &MARCAS,
        "css" => &CSS,
        "scss" | "less" => &COMO_C,
        "lua" => &LUA,
        "rb" | "ruby" => &RUBY,
        _ => return None,
    })
}

pub type Trozos = Vec<(Range<usize>, Clase)>;

/// Trozos con color de una línea, en orden, y lo que queda abierto para la siguiente.
pub fn colorear(idioma: &Idioma, linea: &str, estado: Estado) -> (Trozos, Estado) {
    let mut trozos = Trozos::new();
    let mut i = 0;
    // Lo que viene abierto de la línea anterior.
    if estado != Estado::Nada {
        match cierre(idioma, linea, 0, estado) {
            Some(fin) => {
                trozos.push((0..fin, clase_de(estado)));
                i = fin;
            }
            None => {
                if !linea.is_empty() {
                    trozos.push((0..linea.len(), clase_de(estado)));
                }
                return (trozos, estado);
            }
        }
    }
    while let Some(c) = linea[i..].chars().next() {
        let resto = &linea[i..];
        let dentro = resto.len();
        let previo = linea[..i].chars().next_back();
        let en_palabra = previo.is_some_and(|p| p.is_alphanumeric() || p == '_');

        if let Some((nuevo, largo)) = apertura(idioma, resto, en_palabra) {
            match cierre(idioma, linea, i + largo, nuevo) {
                Some(fin) => {
                    trozos.push((i..fin, clase_de(nuevo)));
                    i = fin;
                    continue;
                }
                None => {
                    trozos.push((i..linea.len(), clase_de(nuevo)));
                    return (trozos, nuevo);
                }
            }
        }
        // En shell y YAML, `a#b` no es un comentario.
        let comenta = idioma.linea.iter().any(|marca| {
            resto.starts_with(marca) && (*marca != "#" || previo.is_none_or(char::is_whitespace))
        });
        if comenta {
            trozos.push((i..linea.len(), Clase::Comentario));
            break;
        }
        if idioma.rust && c == '\'' {
            // `'a'` es un carácter; `'a` sola, un tiempo de vida.
            if let Some(largo) = caracter_de_rust(resto) {
                trozos.push((i..i + largo, Clase::Cadena));
                i += largo;
                continue;
            }
        }
        if idioma.comillas.contains(c) {
            let fin =
                fin_de_cadena(resto, c.len_utf8(), &resto[..c.len_utf8()], true).unwrap_or(dentro);
            trozos.push((i..i + fin, Clase::Cadena));
            i += fin;
            continue;
        }
        if c.is_alphanumeric() || c == '_' {
            let largo = resto
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(dentro);
            let palabra = &resto[..largo];
            if c.is_ascii_digit() && !en_palabra {
                trozos.push((i..i + largo, Clase::Numero));
            } else if es_clave(idioma, palabra) {
                trozos.push((i..i + largo, Clase::Clave));
            }
            i += largo;
            continue;
        }
        i += c.len_utf8();
    }
    (trozos, Estado::Nada)
}

fn clase_de(estado: Estado) -> Clase {
    match estado {
        Estado::Comentario => Clase::Comentario,
        _ => Clase::Cadena,
    }
}

fn es_clave(idioma: &Idioma, palabra: &str) -> bool {
    if idioma.sin_mayusculas {
        idioma
            .claves
            .iter()
            .any(|c| c.eq_ignore_ascii_case(palabra))
    } else {
        idioma.claves.contains(&palabra)
    }
}

/// Algo que puede ocupar varias líneas y empieza aquí, y cuánto mide su comienzo.
fn apertura(idioma: &Idioma, resto: &str, en_palabra: bool) -> Option<(Estado, usize)> {
    if let Some((abre, _)) = idioma.bloque
        && resto.starts_with(abre)
    {
        return Some((Estado::Comentario, abre.len()));
    }
    if idioma.rust
        && !en_palabra
        && let Some(tras) = resto.strip_prefix('r').or(resto.strip_prefix("br"))
    {
        let marcas = tras.len() - tras.trim_start_matches('#').len();
        if tras[marcas..].starts_with('"') && marcas < 200 {
            let largo = resto.len() - tras.len() + marcas + 1;
            return Some((Estado::Literal(marcas as u8), largo));
        }
    }
    let n = idioma.largas.iter().position(|c| resto.starts_with(c))?;
    Some((Estado::Cadena(n as u8), idioma.largas[n].len()))
}

/// Dónde termina, contando desde el inicio de la línea, lo que está abierto en `desde`.
fn cierre(idioma: &Idioma, linea: &str, desde: usize, estado: Estado) -> Option<usize> {
    let resto = &linea[desde..];
    match estado {
        Estado::Nada => Some(desde),
        Estado::Comentario => {
            let (_, cierra) = idioma.bloque?;
            resto.find(cierra).map(|p| desde + p + cierra.len())
        }
        Estado::Cadena(n) => {
            let comillas = idioma.largas.get(usize::from(n))?;
            fin_de_cadena(resto, 0, comillas, true).map(|p| desde + p)
        }
        Estado::Literal(marcas) => {
            let cierra = format!("\"{}", "#".repeat(usize::from(marcas)));
            resto.find(&cierra).map(|p| desde + p + cierra.len())
        }
    }
}

/// Fin de un texto entre comillas, sin contar las que van tras `\`.
fn fin_de_cadena(texto: &str, desde: usize, comillas: &str, con_escape: bool) -> Option<usize> {
    let mut i = desde;
    while let Some(c) = texto[i..].chars().next() {
        if con_escape && c == '\\' {
            i += 1;
            i += texto[i..].chars().next().map_or(0, char::len_utf8);
        } else if texto[i..].starts_with(comillas) {
            return Some(i + comillas.len());
        } else {
            i += c.len_utf8();
        }
    }
    None
}

fn caracter_de_rust(resto: &str) -> Option<usize> {
    let tras = &resto[1..];
    if tras.starts_with('\\') {
        return fin_de_cadena(resto, 1, "'", true).filter(|fin| *fin <= 12);
    }
    let primero = tras.chars().next()?;
    tras[primero.len_utf8()..]
        .starts_with('\'')
        .then_some(1 + primero.len_utf8() + 1)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn trozos<'a>(idioma: &str, linea: &'a str) -> Vec<(&'a str, Clase)> {
        let (trozos, _) = colorear(idioma_de(idioma).unwrap(), linea, Estado::Nada);
        trozos.into_iter().map(|(r, c)| (&linea[r], c)).collect()
    }

    #[test]
    fn distingue_palabras_textos_numeros_y_comentarios() {
        use Clase::{Cadena, Clave, Comentario, Numero};
        assert_eq!(
            trozos("rs", "let año_2 = \"a \\\" // b\" + 0x1F; // ñ"),
            [
                ("let", Clave),
                ("\"a \\\" // b\"", Cadena),
                ("0x1F", Numero),
                ("// ñ", Comentario)
            ]
        );
        assert_eq!(trozos("sql", "SELECT x"), [("SELECT", Clave)]);
        assert_eq!(trozos("sh", "a#b # c"), [("# c", Comentario)]);
        assert_eq!(trozos("js", "'abierta"), [("'abierta", Cadena)]);
    }

    #[test]
    fn en_rust_un_tiempo_de_vida_no_es_un_texto() {
        use Clase::{Cadena, Clave};
        assert_eq!(trozos("rs", "fn f<'a>(x: &'a str)"), [("fn", Clave)]);
        assert_eq!(
            trozos("rs", "'\\'' 'ñ' '\"'"),
            [("'\\''", Cadena), ("'ñ'", Cadena), ("'\"'", Cadena)]
        );
    }

    #[test]
    fn lo_que_queda_abierto_sigue_en_la_linea_siguiente() {
        let rust = idioma_de("rs").unwrap();
        let (_, estado) = colorear(rust, "a /* b", Estado::Nada);
        assert_eq!(estado, Estado::Comentario);
        let (trozos, estado) = colorear(rust, "c */ let", estado);
        assert_eq!(trozos, [(0..4, Clase::Comentario), (5..8, Clase::Clave)]);
        assert_eq!(estado, Estado::Nada);

        // Una comilla o una barra dentro de un texto literal no lo cierran.
        let (_, estado) = colorear(rust, "r#\"a \" \\", Estado::Nada);
        assert_eq!(estado, Estado::Literal(1));
        assert_eq!(colorear(rust, "fin\"# x", estado).1, Estado::Nada);

        let python = idioma_de("py").unwrap();
        let (_, estado) = colorear(python, "x = \"\"\"uno", Estado::Nada);
        assert_eq!(estado, Estado::Cadena(0));
        assert_eq!(colorear(python, "", estado).1, estado);
    }

    #[test]
    fn no_falla_con_ninguna_linea_ni_se_solapa() {
        let raras = [
            "",
            "\\",
            "\"\\",
            "'",
            "'\\",
            "r#",
            "r\"",
            "br##\"ñ",
            "/*",
            "*/",
            "ñ'ñ\"ñ",
            "🦀'🦀'",
            "\"\"\"",
            "'''\\",
            "<!--",
            "--[[",
            "`${a}`",
        ];
        for idioma in [
            "rs", "js", "py", "sh", "ps1", "toml", "sql", "html", "lua", "css",
        ] {
            let idioma = idioma_de(idioma).unwrap();
            for linea in raras {
                for estado in [Estado::Nada, Estado::Comentario, Estado::Cadena(0)] {
                    let (trozos, _) = colorear(idioma, linea, estado);
                    let mut fin = 0;
                    for (rango, _) in trozos {
                        assert!(rango.start >= fin && linea.get(rango.clone()).is_some());
                        fin = rango.end;
                    }
                }
            }
        }
    }
}
