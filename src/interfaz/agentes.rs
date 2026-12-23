//! Agentes de IA que corren en los paneles: cuál es cada uno y desde cuándo.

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

pub struct Agente {
    pub nombre: &'static str,
    /// Desde cuándo se cuentan sus cambios: al empezar o en la última revisión.
    pub desde: Instant,
    pub revisado: bool,
    /// Cómo estaba el repositorio al empezar, para saber qué cambió después.
    pub base: Option<Consulta<git::Base>>,
}

/// Nombre del agente que corre entre los `programas` de un shell, del más cercano al más lejano.
/// `titulo` y `pantalla` solo cuentan cuando los procesos no bastan para saberlo.
pub fn reconocer(
    programas: &[String],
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
    let titulo = titulo.to_lowercase();
    CONOCIDOS
        .iter()
        .find(|(programa, _)| {
            titulo
                .split(|c: char| !c.is_alphanumeric() && c != '-')
                .any(|palabra| palabra == *programa)
        })
        .map(|(_, nombre)| *nombre)
        .or_else(|| (conexion && pantalla().contains("claude code")).then_some("Claude"))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn reconoce_el_agente_por_su_proceso_o_por_el_titulo() {
        let ver = |programas: &[&str], remoto, titulo: &str, pantalla: &str| {
            let programas: Vec<String> = programas.iter().map(|p| (*p).to_owned()).collect();
            reconocer(&programas, remoto, titulo, || pantalla.to_owned())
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
}
