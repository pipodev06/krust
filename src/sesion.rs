//! Sesión guardada: pestañas, divisiones, perfiles y carpetas, para recuperarlas al reabrir.
//! No incluye la salida de las terminales ni los comandos, que pueden contener secretos.

use std::fs::File;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::configuracion::Configuracion;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Ventana {
    pub ancho: f32,
    pub alto: f32,
    pub maximizada: bool,
}

impl Default for Ventana {
    fn default() -> Self {
        Self {
            ancho: 1200.0,
            alto: 720.0,
            maximizada: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Sesion {
    /// Posición de la pestaña que estaba a la vista.
    pub activa: usize,
    pub ventana: Ventana,
    pub pestanas: Vec<PestanaGuardada>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct PestanaGuardada {
    #[serde(default)]
    pub nombre: Option<String>,
    /// Cuál de sus paneles tenía el foco, contando en orden de lectura.
    #[serde(default)]
    pub enfocado: usize,
    pub contenido: NodoGuardado,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "tipo", rename_all = "lowercase")]
pub enum NodoGuardado {
    Panel {
        /// Nombre del perfil. No se copian sus argumentos: mandan los de la configuración.
        perfil: String,
        #[serde(default)]
        carpeta: String,
    },
    Division {
        /// Uno al lado del otro; si no, uno encima del otro.
        lado_a_lado: bool,
        proporcion: f32,
        primero: Box<NodoGuardado>,
        segundo: Box<NodoGuardado>,
    },
}

impl NodoGuardado {
    /// Perfil y carpeta de cada panel, en orden de lectura.
    pub fn paneles(&self) -> Vec<(&str, &str)> {
        match self {
            Self::Panel { perfil, carpeta } => vec![(perfil, carpeta)],
            Self::Division {
                primero, segundo, ..
            } => [primero.paneles(), segundo.paneles()].concat(),
        }
    }
}

/// Permiso para recuperar y guardar la sesión: lo tiene una sola ventana a la vez y se suelta
/// al cerrarla, aunque sea por un fallo.
pub struct Guardian {
    ruta: PathBuf,
    _candado: File,
}

impl Guardian {
    /// `None` si otra ventana ya se encarga de la sesión o no hay dónde guardarla.
    pub fn tomar() -> Option<Self> {
        Self::tomar_en(Configuracion::ruta()?.parent()?)
    }

    fn tomar_en(carpeta: &Path) -> Option<Self> {
        std::fs::create_dir_all(carpeta).ok()?;
        let candado = File::create(carpeta.join("sesion.lock")).ok()?;
        candado.try_lock().ok()?;
        Some(Self {
            ruta: carpeta.join("sesion.toml"),
            _candado: candado,
        })
    }

    /// Sesión anterior; `Ok(None)` si no hay. Si el archivo está dañado lo aparta y avisa.
    pub fn leer(&self) -> Result<Option<Sesion>, String> {
        let texto = match std::fs::read_to_string(&self.ruta) {
            Ok(texto) => texto,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("No se pudo leer la sesión anterior: {e}")),
        };
        match toml::from_str(&texto) {
            Ok(sesion) => Ok(Some(sesion)),
            Err(_) => {
                let apartada = self.ruta.with_file_name("sesion-danada.toml");
                let _ = std::fs::rename(&self.ruta, apartada);
                Err(
                    "La sesión guardada estaba dañada; se apartó como sesion-danada.toml."
                        .to_owned(),
                )
            }
        }
    }

    /// Escribe en un archivo aparte y lo cambia de nombre: un corte a medias no daña el anterior.
    pub fn guardar(&self, sesion: &Sesion) -> Result<(), String> {
        let texto =
            toml::to_string(sesion).map_err(|e| format!("No se pudo preparar la sesión: {e}"))?;
        let temporal = self.ruta.with_extension("toml.tmp");
        std::fs::write(&temporal, texto)
            .and_then(|()| std::fs::rename(&temporal, &self.ruta))
            .map_err(|e| format!("No se pudo guardar la sesión: {e}"))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn carpeta_de_prueba(nombre: &str) -> PathBuf {
        let carpeta =
            std::env::temp_dir().join(format!("krust_sesion_{nombre}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&carpeta);
        carpeta
    }

    fn panel(perfil: &str, carpeta: &str) -> NodoGuardado {
        NodoGuardado::Panel {
            perfil: perfil.to_owned(),
            carpeta: carpeta.to_owned(),
        }
    }

    fn ejemplo() -> Sesion {
        Sesion {
            activa: 1,
            ventana: Ventana {
                ancho: 1000.0,
                alto: 600.0,
                maximizada: true,
            },
            pestanas: vec![
                PestanaGuardada {
                    nombre: Some("Diseño «web»".to_owned()),
                    enfocado: 2,
                    contenido: NodoGuardado::Division {
                        lado_a_lado: true,
                        proporcion: 0.3,
                        primero: Box::new(panel("Git Bash", "")),
                        segundo: Box::new(NodoGuardado::Division {
                            lado_a_lado: false,
                            proporcion: 0.5,
                            primero: Box::new(panel("PowerShell 7", r"D:\Mis cosas\año")),
                            segundo: Box::new(panel("WSL", "")),
                        }),
                    },
                },
                PestanaGuardada {
                    nombre: None,
                    enfocado: 0,
                    contenido: panel("Símbolo del sistema", r"C:\"),
                },
            ],
        }
    }

    #[test]
    fn la_sesion_se_guarda_y_se_lee_igual() {
        let carpeta = carpeta_de_prueba("igual");
        let guardian = Guardian::tomar_en(&carpeta).unwrap();
        assert_eq!(guardian.leer(), Ok(None), "la primera vez no hay sesión");
        guardian.guardar(&Sesion::default()).unwrap();
        guardian.guardar(&ejemplo()).unwrap();
        assert_eq!(guardian.leer(), Ok(Some(ejemplo())));
        drop(guardian);
        std::fs::remove_dir_all(carpeta).ok();
    }

    #[test]
    fn un_archivo_danado_se_aparta_y_avisa() {
        let carpeta = carpeta_de_prueba("danada");
        let guardian = Guardian::tomar_en(&carpeta).unwrap();
        std::fs::write(carpeta.join("sesion.toml"), "pestanas = [[[").unwrap();
        assert!(guardian.leer().is_err());
        assert!(carpeta.join("sesion-danada.toml").exists());
        assert_eq!(guardian.leer(), Ok(None));
        drop(guardian);
        std::fs::remove_dir_all(carpeta).ok();
    }

    #[test]
    fn solo_una_ventana_se_encarga_de_la_sesion() {
        let carpeta = carpeta_de_prueba("candado");
        let primera = Guardian::tomar_en(&carpeta).unwrap();
        assert!(Guardian::tomar_en(&carpeta).is_none());
        drop(primera);
        assert!(Guardian::tomar_en(&carpeta).is_some());
        std::fs::remove_dir_all(carpeta).ok();
    }
}
