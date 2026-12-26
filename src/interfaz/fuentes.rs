//! Fuentes para la terminal: las monoespaciadas del sistema y las que el usuario añade.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use eframe::egui;
use skrifa::raw::TableProvider;
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};

use crate::configuracion::Configuracion;

const PESO_NEGRITA: f32 = 700.0;

#[derive(Clone, PartialEq, Debug)]
pub struct Fuente {
    pub nombre: String,
    pub ruta: String,
}

/// Carpeta del usuario para sus fuentes, junto a `config.toml`.
pub fn carpeta_propia() -> Option<PathBuf> {
    Some(Configuracion::ruta()?.parent()?.join("fuentes"))
}

fn carpetas_del_sistema() -> Vec<PathBuf> {
    let mut carpetas = Vec::new();
    if cfg!(windows) {
        let raiz = std::env::var_os("WINDIR").map_or_else(|| "C:\\Windows".into(), PathBuf::from);
        carpetas.push(raiz.join("Fonts"));
        if let Some(local) = dirs::data_local_dir() {
            carpetas.push(local.join("Microsoft").join("Windows").join("Fonts"));
        }
    } else if cfg!(target_os = "macos") {
        carpetas.push("/System/Library/Fonts".into());
        carpetas.push("/Library/Fonts".into());
        carpetas.extend(dirs::font_dir());
    } else {
        carpetas.push("/usr/share/fonts".into());
        carpetas.push("/usr/local/share/fonts".into());
        carpetas.extend(dirs::font_dir());
    }
    carpetas
}

/// Archivos `.ttf` y `.otf` de una carpeta y sus subcarpetas.
fn archivos_de(carpeta: &Path, niveles: usize, lista: &mut Vec<PathBuf>) {
    let Ok(entradas) = std::fs::read_dir(carpeta) else {
        return;
    };
    for entrada in entradas.flatten() {
        let ruta = entrada.path();
        let es_fuente = ruta
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("otf"));
        if es_fuente {
            lista.push(ruta);
        } else if niveles > 0 && entrada.file_type().is_ok_and(|t| t.is_dir()) {
            archivos_de(&ruta, niveles - 1, lista);
        }
    }
}

/// Lee solo la cabecera para saber si la fuente se declara monoespaciada: abrir completas todas
/// las del sistema serían cientos de megas.
fn se_declara_monoespaciada(ruta: &Path) -> Option<bool> {
    let mut archivo = File::open(ruta).ok()?;
    let mut cabecera = [0; 12];
    archivo.read_exact(&mut cabecera).ok()?;
    let tablas = u16::from_be_bytes([cabecera[4], cabecera[5]]);
    for _ in 0..tablas {
        let mut tabla = [0; 16];
        archivo.read_exact(&mut tabla).ok()?;
        if &tabla[..4] == b"post" {
            let inicio = u32::from_be_bytes([tabla[8], tabla[9], tabla[10], tabla[11]]);
            archivo.seek(SeekFrom::Start(u64::from(inicio) + 12)).ok()?;
            let mut fija = [0; 4];
            archivo.read_exact(&mut fija).ok()?;
            return Some(fija != [0; 4]);
        }
    }
    None
}

/// Lee un archivo de fuente y comprueba que se pueda usar: egui se cierra con uno dañado.
pub fn leer(ruta: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(ruta)
        .map_err(|e| format!("No se pudo leer la fuente «{}»: {e}", ruta.display()))?;
    let completa = FontRef::from_index(&bytes, 0).is_ok_and(|f| {
        f.head().is_ok()
            && f.hhea().is_ok()
            && f.maxp().is_ok()
            && f.hmtx().is_ok()
            && f.charmap().map('M').is_some()
    });
    if completa {
        Ok(bytes)
    } else {
        Err(format!(
            "«{}» no es una fuente .ttf u .otf válida para la terminal.",
            ruta.display()
        ))
    }
}

/// Nombre de la fuente y si es la variante normal (ni negrita ni cursiva).
fn describir(ruta: &Path) -> Option<(Fuente, bool)> {
    let bytes = leer(ruta).ok()?;
    let fuente = FontRef::from_index(&bytes, 0).ok()?;
    let texto = |id| {
        fuente
            .localized_strings(id)
            .english_or_first()
            .map(|t| t.chars().collect::<String>())
    };
    let nombre = texto(StringId::TYPOGRAPHIC_FAMILY_NAME)
        .or_else(|| texto(StringId::FAMILY_NAME))
        .filter(|n| !n.trim().is_empty())
        .or_else(|| ruta.file_stem().map(|n| n.to_string_lossy().into_owned()))?;
    let atributos = fuente.attributes();
    let normal = atributos.weight == skrifa::attribute::Weight::NORMAL
        && atributos.style == skrifa::attribute::Style::Normal;
    Some((
        Fuente {
            nombre,
            ruta: ruta.to_string_lossy().into_owned(),
        },
        normal,
    ))
}

/// Familia de egui con la negrita de la terminal. Solo está si la fuente tiene una.
pub const NEGRITA: &str = "negrita";

/// La negrita de una fuente: ella misma con otro peso, si es variable, o el archivo de al lado.
pub fn negrita_de(ruta: &Path, bytes: &[u8]) -> Option<egui::FontData> {
    let peso = skrifa::Tag::new(b"wght");
    let fuente = FontRef::from_index(bytes, 0).ok()?;
    let ejes = fuente.axes();
    if ejes
        .iter()
        .any(|e| e.tag() == peso && e.max_value() >= PESO_NEGRITA)
    {
        let mut datos = egui::FontData::from_owned(bytes.to_vec());
        datos.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", PESO_NEGRITA)]);
        return Some(datos);
    }
    // Leer toda la carpeta del sistema tardaría: solo las que empiezan igual.
    let inicio = |r: &Path| -> Option<String> {
        let nombre = r.file_stem()?.to_string_lossy().to_lowercase();
        Some(nombre.chars().take(6).collect())
    };
    let (nombre, prefijo) = (describir(ruta)?.0.nombre, inicio(ruta)?);
    let mut vecinas = Vec::new();
    archivos_de(ruta.parent()?, 0, &mut vecinas);
    vecinas
        .into_iter()
        .filter(|r| inicio(r).as_ref() == Some(&prefijo))
        .find_map(|r| {
            let bytes = leer(&r).ok()?;
            let atributos = FontRef::from_index(&bytes, 0).ok()?.attributes();
            let sirve = atributos.weight == skrifa::attribute::Weight::BOLD
                && atributos.style == skrifa::attribute::Style::Normal
                && describir(&r)?.0.nombre == nombre;
            sirve.then(|| egui::FontData::from_owned(bytes))
        })
}

/// Fuentes que se ofrecen: las del usuario, las que acompañan a la `actual` y las monoespaciadas
/// del sistema. Tarda: se llama desde otro hilo.
pub fn buscar(actual: &str) -> Vec<Fuente> {
    let mut lista: Vec<Fuente> = Vec::new();
    let mut agregar = |f: Fuente| {
        if !lista
            .iter()
            .any(|o| o.nombre == f.nombre || o.ruta == f.ruta)
        {
            lista.push(f);
        }
    };
    // La elegida va primero para que otra con el mismo nombre no ocupe su lugar.
    let actual = Path::new(actual.trim());
    if let Some((f, _)) = describir(actual) {
        agregar(f);
    }
    let mut propias = Vec::new();
    if let Some(carpeta) = carpeta_propia() {
        archivos_de(&carpeta, 1, &mut propias);
    }
    if let Some(vecinas) = actual.parent().filter(|c| c.is_absolute()) {
        archivos_de(vecinas, 0, &mut propias);
    }
    for ruta in propias {
        let vecina_del_sistema = carpetas_del_sistema().iter().any(|c| ruta.starts_with(c));
        if !vecina_del_sistema && let Some((f, _)) = describir(&ruta) {
            agregar(f);
        }
    }
    let mut sistema = Vec::new();
    for carpeta in carpetas_del_sistema() {
        archivos_de(&carpeta, 4, &mut sistema);
    }
    for ruta in sistema {
        if se_declara_monoespaciada(&ruta) == Some(true)
            && let Some((f, true)) = describir(&ruta)
        {
            agregar(f);
        }
    }
    lista.sort_by_key(|f| f.nombre.to_lowercase());
    lista
}

/// Copia una fuente a la carpeta del usuario, para que siga disponible aunque se mueva la original.
pub fn agregar(origen: &Path) -> Result<Fuente, String> {
    let bytes = leer(origen)?;
    let carpeta = carpeta_propia().ok_or("No se encontró la carpeta de configuración.")?;
    let nombre = origen.file_name().ok_or("Falta el nombre del archivo.")?;
    let destino = carpeta.join(nombre);
    match std::fs::read(&destino) {
        Ok(existente) if existente == bytes => {}
        Ok(_) => {
            return Err(format!(
                "Ya hay otra fuente llamada «{}» en «{}».",
                nombre.to_string_lossy(),
                carpeta.display()
            ));
        }
        Err(_) => std::fs::create_dir_all(&carpeta)
            .and_then(|()| std::fs::write(&destino, &bytes))
            .map_err(|e| format!("No se pudo copiar la fuente: {e}"))?,
    }
    describir(&destino)
        .map(|(f, _)| f)
        .ok_or_else(|| "No se pudo leer la fuente copiada.".to_owned())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn reconoce_la_fuente_incluida_y_rechaza_las_danadas() {
        let incluida = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("recursos/fuentes/JetBrainsMonoNerdFontMono-Regular.ttf");
        let (fuente, normal) = describir(&incluida).unwrap();
        assert!(fuente.nombre.contains("JetBrains"), "{}", fuente.nombre);
        assert!(normal);
        assert_eq!(se_declara_monoespaciada(&incluida), Some(true));

        let bytes = std::fs::read(&incluida).unwrap();
        let danada = std::env::temp_dir().join(format!("krust_{}.ttf", std::process::id()));
        for largo in [0, 3, 400, 20_000] {
            std::fs::write(&danada, &bytes[..largo]).unwrap();
            assert!(leer(&danada).is_err(), "{largo} bytes");
        }
        std::fs::remove_file(danada).ok();
    }
}
