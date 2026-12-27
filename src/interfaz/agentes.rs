//! Agentes de IA que corren en los paneles: cuál es cada uno y desde cuándo.

use std::sync::Arc;
use std::time::Instant;

use super::consulta::Consulta;
use super::git;

/// Programa (sin extensión) y nombre con el que se muestra.
const CONOCIDOS: [(&str, &str); 9] = [
    ("claude", "Claude"),
    ("codex", "Codex"),
    ("opencode", "OpenCode"),
    ("gemini", "Gemini"),
    ("copilot", "Copilot"),
    ("cursor-agent", "Cursor"),
    ("aider", "Aider"),
    ("goose", "Goose"),
    ("amp", "Amp"),
];

/// Programas que pueden llevar un agente dentro sin que se vea en la lista de procesos: intérpretes
/// y conexiones a otro sistema.
const INTERPRETES: [&str; 4] = ["node", "bun", "python", "python3"];
const CONEXIONES: [&str; 4] = ["ssh", "wsl", "wslhost", "docker"];

/// Nombres de programa con los que se conoce a un agente.
pub fn programas_de(agente: &str) -> impl Iterator<Item = &'static str> {
    CONOCIDOS
        .iter()
        .filter(move |(_, nombre)| *nombre == agente)
        .map(|(programa, _)| *programa)
}

/// Desde qué momento se cuentan los cambios del repositorio.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cuenta {
    /// Desde que empezó el agente.
    Inicio,
    /// Desde que el usuario marcó lo anterior como revisado.
    Revision,
    /// Desde que el usuario pidió seguirlos, con el agente ya en marcha.
    Seguimiento,
}

pub struct Agente {
    pub nombre: &'static str,
    pub desde: Instant,
    pub cuenta: Cuenta,
    /// Cómo estaba el repositorio al empezar, para saber qué cambió después.
    pub base: Option<Consulta<Arc<git::Base>>>,
}

/// Nombre del agente que corre entre los `programas` de un shell, del más cercano al más lejano.
/// `titulo` y `pantalla` solo cuentan cuando los procesos no bastan para saberlo. `actual` es el que
/// se había reconocido: el título de un agente cambia con su tarea y deja de nombrarlo.
pub fn reconocer(
    programas: &[String],
    actual: Option<&'static str>,
    remoto: bool,
    titulo: &str,
    pantalla: impl FnOnce() -> String,
) -> Option<&'static str> {
    let nombres: Vec<String> = programas
        .iter()
        .map(|p| {
            let p = p.rsplit(['/', '\\']).next().unwrap_or(p).to_lowercase();
            p.strip_suffix(".exe").map(str::to_owned).unwrap_or(p)
        })
        .collect();
    let conocido = |n: &String| CONOCIDOS.iter().find(|(p, _)| p == n).map(|(_, n)| *n);
    if let Some(nombre) = nombres.iter().find_map(conocido) {
        return Some(nombre);
    }
    let hay = |lista: &[&str]| nombres.iter().any(|n| lista.contains(&n.as_str()));
    let conexion = remoto || hay(&CONEXIONES);
    if !conexion && !hay(&INTERPRETES) {
        return None;
    }
    let con_marca = titulo.starts_with(es_marca);
    let titulo = titulo.to_lowercase();
    CONOCIDOS
        .iter()
        .find(|(programa, _)| {
            titulo
                .split(|c: char| !c.is_alphanumeric() && c != '-')
                .any(|palabra| palabra == *programa)
        })
        .map(|(_, nombre)| *nombre)
        // El intérprete termina con su agente; una conexión sigue abierta después.
        .or_else(|| actual.filter(|_| con_marca || !conexion))
        .or_else(|| titulo.starts_with('✳').then_some("Claude"))
        .or_else(|| (conexion && pantalla().contains("claude code")).then_some("Claude"))
}

/// Un agente pone delante de su título un asterisco o, mientras trabaja, algo que gira; cuál es cambia
/// entre versiones. No cuentan las flechas, que algunos shells ponen en el suyo.
fn es_marca(c: char) -> bool {
    ('\u{2200}'..='\u{2bff}').contains(&c) && !('\u{2794}'..='\u{27bf}').contains(&c)
}

/// Símbolo que puede faltar en la letra de la interfaz, donde saldría un cuadro vacío.
pub fn es_adorno(c: char) -> bool {
    !c.is_ascii() && !c.is_alphanumeric() && !"«“‘¿¡…".contains(c)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn reconoce_el_agente_por_su_proceso_o_por_el_titulo() {
        let ver = |programas: &[&str], remoto, titulo: &str, pantalla: &str| {
            let programas: Vec<String> = programas.iter().map(|p| (*p).to_owned()).collect();
            reconocer(&programas, None, remoto, titulo, || pantalla.to_owned())
        };
        assert_eq!(
            ver(&["claude.exe"], false, "✳ Arreglar", ""),
            Some("Claude")
        );
        assert_eq!(
            ver(&["node.exe", "codex.exe"], false, "", ""),
            Some("Codex")
        );
        assert_eq!(
            ver(&["/usr/local/bin/claude"], false, "", ""),
            Some("Claude")
        );
        assert_eq!(
            ver(&["node.exe"], false, "Gemini - krust", ""),
            Some("Gemini")
        );
        assert_eq!(ver(&[], true, "", "claude code v2"), Some("Claude"));
        // Al salir quedan el título y el texto en pantalla, pero ya no corre.
        assert_eq!(ver(&[], false, "claude", "claude code v2"), None);
        assert_eq!(ver(&["node.exe"], false, "ejemplo", "claude code"), None);
    }

    #[test]
    fn un_agente_sigue_siendolo_aunque_su_titulo_ya_no_lo_nombre() {
        let sigue = |programas: &[&str], remoto, titulo: &str| {
            let programas: Vec<String> = programas.iter().map(|p| (*p).to_owned()).collect();
            reconocer(&programas, Some("Claude"), remoto, titulo, String::new)
        };
        assert_eq!(sigue(&["pwsh.exe", "node.exe"], false, "x"), Some("Claude"));
        assert_eq!(sigue(&["pwsh.exe"], false, "✳ x"), None);
        assert_eq!(sigue(&["ssh.exe"], true, "⠐ Arreglar"), Some("Claude"));
        assert_eq!(sigue(&["ssh.exe"], true, "◐ Arreglar"), Some("Claude"));
        assert_eq!(sigue(&["ssh.exe"], true, "➜ ~"), None);
        // De vuelta en el shell del servidor.
        assert_eq!(sigue(&["ssh.exe"], true, "yo@servidor: ~"), None);
    }
}
