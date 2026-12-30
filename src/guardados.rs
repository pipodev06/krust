//! Comandos guardados con un nombre, para escribirlos en una terminal desde el buscador general.
//! Solo los escribe el usuario: nunca se copian de lo que corrió, que puede contener secretos.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::configuracion::Configuracion;
use crate::proyectos::mismo_nombre;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Guardado {
    pub nombre: String,
    /// Puede tener varias líneas.
    pub comando: String,
    /// Pulsa Intro después de escribirlo.
    #[serde(default)]
    pub ejecutar: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct Archivo {
    #[serde(default)]
    comandos: Vec<Guardado>,
}

fn ruta() -> Result<PathBuf, String> {
    Configuracion::ruta()
        .and_then(|r| Some(r.parent()?.join("comandos.toml")))
        .ok_or_else(|| "No se encontró la carpeta de configuración.".to_owned())
}

pub fn leer() -> Result<Vec<Guardado>, String> {
    leer_de(&ruta()?)
}

/// Cambia el que se llamaba `anterior`, o agrega uno.
pub fn guardar(anterior: Option<&str>, nuevo: Guardado) -> Result<Vec<Guardado>, String> {
    guardar_en(&ruta()?, anterior, nuevo)
}

pub fn quitar(nombre: &str) -> Result<Vec<Guardado>, String> {
    quitar_de(&ruta()?, nombre)
}

fn leer_de(ruta: &Path) -> Result<Vec<Guardado>, String> {
    let texto = match std::fs::read_to_string(ruta) {
        Ok(texto) => texto,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("No se pudieron leer los comandos: {e}")),
    };
    toml::from_str::<Archivo>(&texto)
        .map(|a| a.comandos)
        .map_err(|e| {
            let linea = e
                .span()
                .map_or(1, |s| texto[..s.start].matches('\n').count() + 1);
            format!("Hay un error en comandos.toml, línea {linea}: corrígelo o bórralo.")
        })
}

/// Con el archivo dañado no se escribe nada: se perderían los demás.
fn guardar_en(
    ruta: &Path,
    anterior: Option<&str>,
    nuevo: Guardado,
) -> Result<Vec<Guardado>, String> {
    let mut comandos = leer_de(ruta)?;
    let es = |g: &Guardado, nombre: &str| mismo_nombre(&g.nombre, nombre);
    let lugar = anterior.and_then(|a| comandos.iter().position(|g| es(g, a)));
    let repetido = comandos
        .iter()
        .enumerate()
        .any(|(i, g)| Some(i) != lugar && es(g, &nuevo.nombre));
    if repetido {
        return Err("Ya hay un comando con ese nombre.".to_owned());
    }
    match lugar {
        Some(lugar) => comandos[lugar] = nuevo,
        None => comandos.push(nuevo),
    }
    escribir(ruta, comandos)
}

fn quitar_de(ruta: &Path, nombre: &str) -> Result<Vec<Guardado>, String> {
    let mut comandos = leer_de(ruta)?;
    comandos.retain(|g| !mismo_nombre(&g.nombre, nombre));
    escribir(ruta, comandos)
}

fn escribir(ruta: &Path, comandos: Vec<Guardado>) -> Result<Vec<Guardado>, String> {
    let archivo = Archivo { comandos };
    let texto = toml::to_string(&archivo)
        .map_err(|e| format!("No se pudieron preparar los comandos: {e}"))?;
    let temporal = ruta.with_extension("toml.tmp");
    if let Some(carpeta) = ruta.parent() {
        let _ = std::fs::create_dir_all(carpeta);
    }
    std::fs::write(&temporal, texto)
        .and_then(|()| std::fs::rename(&temporal, ruta))
        .map_err(|e| format!("No se pudieron guardar los comandos: {e}"))?;
    Ok(archivo.comandos)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn uno(nombre: &str, comando: &str) -> Guardado {
        Guardado {
            nombre: nombre.to_owned(),
            comando: comando.to_owned(),
            ejecutar: false,
        }
    }

    #[test]
    fn se_agregan_se_renombran_sin_repetirse_y_se_quitan() {
        let carpeta = std::env::temp_dir().join(format!("krust_comandos_{}", std::process::id()));
        let ruta = carpeta.join("comandos.toml");
        assert_eq!(leer_de(&ruta), Ok(Vec::new()));
        guardar_en(&ruta, None, uno("Logs", "docker logs -f web\necho \"fin\"")).unwrap();
        guardar_en(&ruta, None, uno("Estado", "git status")).unwrap();
        assert!(guardar_en(&ruta, None, uno("LOGS", "x")).is_err());
        assert!(guardar_en(&ruta, Some("Estado"), uno("logs", "x")).is_err());
        guardar_en(&ruta, Some("estado"), uno("Estado corto", "git status -sb")).unwrap();
        let esperados = [
            uno("Logs", "docker logs -f web\necho \"fin\""),
            uno("Estado corto", "git status -sb"),
        ];
        assert_eq!(leer_de(&ruta).unwrap(), esperados);
        assert_eq!(quitar_de(&ruta, "logs").unwrap(), esperados[1..]);

        std::fs::write(&ruta, "comandos = [[").unwrap();
        assert!(guardar_en(&ruta, None, uno("Otro", "x")).is_err());
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "comandos = [[");
        std::fs::remove_dir_all(carpeta).ok();
    }
}
