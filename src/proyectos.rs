//! Proyectos: pestañas guardadas con sus divisiones, carpetas y los comandos con los que empieza
//! cada panel. Los comandos solo los escribe el usuario: nunca se copian de lo que corrió en una
//! terminal, que puede contener secretos.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::configuracion::Configuracion;
use crate::sesion::NodoGuardado;

const MAX_NOMBRE: usize = 60;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Proyecto {
    pub nombre: String,
    /// Panel que recibe el foco, contando en orden de lectura.
    #[serde(default)]
    pub enfocado: usize,
    /// Un comando por panel, en orden de lectura; vacío, ninguno.
    #[serde(default)]
    pub comandos: Vec<String>,
    pub contenido: NodoGuardado,
}

#[derive(Serialize, Deserialize, Default)]
struct Archivo {
    #[serde(default)]
    proyectos: Vec<Proyecto>,
}

fn ruta() -> Result<PathBuf, String> {
    Configuracion::ruta()
        .and_then(|r| Some(r.parent()?.join("proyectos.toml")))
        .ok_or_else(|| "No se encontró la carpeta de configuración.".to_owned())
}

pub fn leer() -> Result<Vec<Proyecto>, String> {
    leer_de(&ruta()?)
}

/// Agrega el proyecto, o reemplaza el que tenga su nombre.
pub fn guardar(proyecto: Proyecto) -> Result<(), String> {
    guardar_en(&ruta()?, proyecto)
}

pub fn quitar(nombre: &str) -> Result<(), String> {
    quitar_de(&ruta()?, nombre)
}

/// El nombre tal como se guarda.
pub fn limpiar_nombre(nombre: &str) -> String {
    nombre.trim().chars().take(MAX_NOMBRE).collect()
}

pub fn mismo_nombre(uno: &str, otro: &str) -> bool {
    uno.to_lowercase() == otro.to_lowercase()
}

fn leer_de(ruta: &Path) -> Result<Vec<Proyecto>, String> {
    let texto = match std::fs::read_to_string(ruta) {
        Ok(texto) => texto,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("No se pudieron leer los proyectos: {e}")),
    };
    toml::from_str::<Archivo>(&texto)
        .map(|a| a.proyectos)
        .map_err(|e| {
            format!(
                "Hay un error en proyectos.toml, línea {}: corrígelo o bórralo.",
                e.span()
                    .map_or(1, |s| texto[..s.start].matches('\n').count() + 1)
            )
        })
}

/// Con el archivo dañado no se escribe nada: se perderían los demás proyectos.
fn guardar_en(ruta: &Path, proyecto: Proyecto) -> Result<(), String> {
    let mut proyectos = leer_de(ruta)?;
    match proyectos
        .iter_mut()
        .find(|p| mismo_nombre(&p.nombre, &proyecto.nombre))
    {
        Some(anterior) => *anterior = proyecto,
        None => proyectos.push(proyecto),
    }
    escribir(ruta, proyectos)
}

fn quitar_de(ruta: &Path, nombre: &str) -> Result<(), String> {
    let mut proyectos = leer_de(ruta)?;
    proyectos.retain(|p| !mismo_nombre(&p.nombre, nombre));
    escribir(ruta, proyectos)
}

fn escribir(ruta: &Path, proyectos: Vec<Proyecto>) -> Result<(), String> {
    let texto = toml::to_string(&Archivo { proyectos })
        .map_err(|e| format!("No se pudieron preparar los proyectos: {e}"))?;
    let temporal = ruta.with_extension("toml.tmp");
    if let Some(carpeta) = ruta.parent() {
        let _ = std::fs::create_dir_all(carpeta);
    }
    std::fs::write(&temporal, texto)
        .and_then(|()| std::fs::rename(&temporal, ruta))
        .map_err(|e| format!("No se pudieron guardar los proyectos: {e}"))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn proyecto(nombre: &str, comando: &str) -> Proyecto {
        let panel = |carpeta: &str| {
            Box::new(NodoGuardado::Panel {
                perfil: "PowerShell 7".to_owned(),
                carpeta: carpeta.to_owned(),
            })
        };
        Proyecto {
            nombre: nombre.to_owned(),
            enfocado: 1,
            comandos: vec![comando.to_owned(), String::new()],
            contenido: NodoGuardado::Division {
                lado_a_lado: true,
                proporcion: 0.4,
                primero: panel(r"D:\web"),
                segundo: panel(""),
            },
        }
    }

    #[test]
    fn se_guardan_se_reemplazan_por_nombre_y_se_quitan() {
        let carpeta = std::env::temp_dir().join(format!("krust_proyectos_{}", std::process::id()));
        let ruta = carpeta.join("proyectos.toml");
        assert_eq!(leer_de(&ruta), Ok(Vec::new()));
        guardar_en(&ruta, proyecto("Web", "pnpm dev")).unwrap();
        guardar_en(&ruta, proyecto("Datos", "")).unwrap();
        guardar_en(&ruta, proyecto("WEB", "pnpm start")).unwrap();
        let esperados = [proyecto("WEB", "pnpm start"), proyecto("Datos", "")];
        assert_eq!(leer_de(&ruta).unwrap(), esperados);
        quitar_de(&ruta, "web").unwrap();
        assert_eq!(leer_de(&ruta).unwrap(), esperados[1..]);

        std::fs::write(&ruta, "proyectos = [[").unwrap();
        assert!(guardar_en(&ruta, proyecto("Otro", "")).is_err());
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "proyectos = [[");
        std::fs::remove_dir_all(carpeta).ok();
    }
}
