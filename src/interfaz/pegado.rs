//! Lectura del portapapeles y conversión a texto de lo que no lo es: de una imagen o de unos
//! archivos copiados se pega la ruta, que es lo que entienden los shells y los agentes de IA.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::ColorImage;

use super::entrada::nombre_de_shell;

/// Las imágenes pegadas se borran pasado este tiempo.
const CADUCIDAD: Duration = Duration::from_secs(7 * 24 * 3600);
const PREFIJO: &str = "imagen-";

pub enum Contenido {
    Texto(String),
    Archivos(Vec<PathBuf>),
    /// Píxeles RGBA sin premultiplicar.
    Imagen {
        ancho: usize,
        alto: usize,
        rgba: Vec<u8>,
    },
}

/// Lo que hay en el portapapeles: texto, si no archivos copiados y, si no, una imagen.
pub fn leer() -> Option<Contenido> {
    let mut portapapeles = arboard::Clipboard::new().ok()?;
    if let Ok(texto) = portapapeles.get_text()
        && !texto.is_empty()
    {
        return Some(Contenido::Texto(texto));
    }
    if let Ok(archivos) = portapapeles.get().file_list()
        && !archivos.is_empty()
    {
        return Some(Contenido::Archivos(archivos));
    }
    let imagen = portapapeles.get_image().ok()?;
    Some(Contenido::Imagen {
        ancho: imagen.width,
        alto: imagen.height,
        rgba: imagen.bytes.into_owned(),
    })
}

impl Contenido {
    pub fn de_egui(imagen: &ColorImage) -> Self {
        Self::Imagen {
            ancho: imagen.resolution()[0],
            alto: imagen.resolution()[1],
            rgba: imagen
                .pixels()
                .iter()
                .flat_map(|p| p.to_srgba_unmultiplied())
                .collect(),
        }
    }

    /// Texto que se escribe en la terminal. Una imagen se guarda antes en la carpeta temporal.
    /// `programa` es el shell que la recibe: decide cómo van las comillas.
    pub fn en_texto(self, programa: &str) -> Result<String, String> {
        match self {
            Self::Texto(texto) => Ok(texto),
            Self::Archivos(archivos) => {
                let rutas: Vec<String> = archivos
                    .iter()
                    .map(|r| entre_comillas(r, programa))
                    .collect();
                Ok(rutas.join(" "))
            }
            Self::Imagen { .. } => {
                let rutas = self.en_archivos()?;
                Self::Archivos(rutas).en_texto(programa)
            }
        }
    }

    /// Los archivos que hay que enviar a otro equipo. Un texto no tiene.
    pub fn en_archivos(self) -> Result<Vec<PathBuf>, String> {
        match self {
            Self::Texto(_) => Ok(Vec::new()),
            Self::Archivos(archivos) => Ok(archivos),
            Self::Imagen { ancho, alto, rgba } => {
                // En Linux la carpeta temporal es de todos los usuarios.
                let base = dirs::cache_dir().filter(|_| cfg!(target_os = "linux"));
                let carpeta = base.unwrap_or_else(std::env::temp_dir).join("krust");
                guardar_png(&carpeta, ancho, alto, &rgba)
                    .map(|ruta| vec![ruta])
                    .map_err(|e| format!("No se pudo pegar la imagen: {e}"))
            }
        }
    }
}

/// La ruta, entre comillas si el shell la partiría o la interpretaría.
fn entre_comillas(ruta: &Path, programa: &str) -> String {
    let texto = ruta.to_string_lossy();
    let shell = nombre_de_shell(programa);
    let de_windows = matches!(shell.as_str(), "cmd" | "pwsh" | "powershell")
        || (shell.is_empty() && cfg!(windows));
    let sencilla = texto
        .chars()
        .all(|c| c.is_alphanumeric() || "/:._-~".contains(c) || (c == '\\' && de_windows));
    if sencilla {
        return texto.into_owned();
    }
    // Entre comillas dobles, PowerShell y los shells de Unix ejecutarían un `$(...)` del nombre.
    match shell.as_str() {
        // Aquí las simples no agrupan, y un nombre de Windows no puede llevar comillas dobles.
        "cmd" => format!("\"{texto}\""),
        _ if de_windows => {
            // PowerShell también cierra con las tipográficas; dobles, valen por una.
            let mut dentro = String::with_capacity(texto.len() + 2);
            for c in texto.chars() {
                dentro.push(c);
                if "'\u{2018}\u{2019}\u{201a}\u{201b}".contains(c) {
                    dentro.push(c);
                }
            }
            format!("'{dentro}'")
        }
        _ => para_unix(&texto),
    }
}

fn para_unix(texto: &str) -> String {
    format!("'{}'", texto.replace('\'', "'\\''"))
}

fn guardar_png(
    carpeta: &Path,
    ancho: usize,
    alto: usize,
    rgba: &[u8],
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(carpeta)?;
    borrar_antiguas(carpeta);
    let marca = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    let ruta = carpeta.join(format!("{PREFIJO}{marca}.png"));
    image::save_buffer(
        &ruta,
        rgba,
        ancho.try_into()?,
        alto.try_into()?,
        image::ColorType::Rgba8,
    )?;
    Ok(ruta)
}

/// Borra las imágenes que pegó Krust hace tiempo; no toca ningún otro archivo.
fn borrar_antiguas(carpeta: &Path) {
    let Ok(entradas) = std::fs::read_dir(carpeta) else {
        return;
    };
    for entrada in entradas.flatten() {
        let nombre = entrada.file_name().to_string_lossy().into_owned();
        let vieja = entrada
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|m| m.elapsed().is_ok_and(|t| t > CADUCIDAD));
        if vieja && nombre.starts_with(PREFIJO) && nombre.ends_with(".png") {
            let _ = std::fs::remove_file(entrada.path());
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_imagen_se_guarda_en_png_y_se_puede_leer() {
        let carpeta = std::env::temp_dir().join(format!("krust-prueba-{}", std::process::id()));
        let rgba = [255, 0, 0, 255, 0, 0, 255, 128];
        let ruta = guardar_png(&carpeta, 2, 1, &rgba).unwrap();
        let leida = image::open(&ruta).unwrap().into_rgba8();
        std::fs::remove_dir_all(&carpeta).unwrap();
        assert_eq!(leida.dimensions(), (2, 1));
        assert_eq!(leida.into_raw(), rgba);
    }

    #[test]
    fn las_rutas_con_espacios_van_entre_comillas() {
        let texto = |ruta: &str, programa| entre_comillas(Path::new(ruta), programa);
        assert_eq!(texto("a/b.png", "pwsh"), "a/b.png");
        assert_eq!(texto("C:\\a.png", "cmd"), "C:\\a.png");
        assert_eq!(texto("C:\\a.png", "bash.exe"), "'C:\\a.png'");
        assert_eq!(texto("a b.png", "cmd.exe"), "\"a b.png\"");
        // El nombre no puede cerrar las comillas ni ejecutarse.
        assert_eq!(texto("$(x) d'e’.txt", "C:/pwsh.exe"), "'$(x) d''e’’.txt'");
        assert_eq!(texto("$(x) d'e.txt", "bash"), "'$(x) d'\\''e.txt'");
    }
}
