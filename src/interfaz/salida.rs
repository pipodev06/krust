//! Archivo donde se guarda lo que sale en una terminal, mientras el usuario lo pida. Queda en su
//! equipo, sin colores ni órdenes de la terminal.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::configuracion::remoto::nombre_local;

pub struct Archivo {
    archivo: File,
    pub ruta: PathBuf,
}

/// Donde se guarda si no se eligió otra: Descargas no suele estar sincronizada con la nube.
pub fn carpeta_de_fabrica() -> Option<PathBuf> {
    dirs::download_dir().or_else(dirs::home_dir)
}

impl Archivo {
    /// Uno nuevo en `carpeta`, con el nombre de la pestaña y la hora.
    pub fn nuevo(carpeta: &str, titulo: &str) -> Result<Self, String> {
        let carpeta = match carpeta.trim() {
            "" => carpeta_de_fabrica().ok_or("No se encontró la carpeta de descargas.")?,
            propia => PathBuf::from(propia),
        };
        if !carpeta.is_dir() {
            return Err(format!(
                "No existe la carpeta {}. Cámbiala en Ajustes, Terminal.",
                carpeta.display()
            ));
        }
        crear(&carpeta, &nombre_base(titulo, &fecha_local()))
    }

    pub fn escribir(&mut self, texto: &str) -> Result<(), String> {
        self.archivo.write_all(texto.as_bytes()).map_err(|e| {
            let ruta = self.ruta.display();
            format!("Se dejó de guardar la salida en {ruta}: {e}")
        })
    }
}

fn nombre_base(titulo: &str, fecha: &str) -> String {
    let titulo: String = titulo.chars().take(40).collect();
    let titulo = nombre_local(&titulo.split_whitespace().collect::<Vec<_>>().join("-"));
    let titulo = titulo.trim_matches(['_', '-', '.', ' ']);
    if titulo.is_empty() {
        format!("krust-{fecha}")
    } else {
        format!("krust-{titulo}-{fecha}")
    }
}

/// Nunca escribe sobre uno que ya existe.
fn crear(carpeta: &Path, base: &str) -> Result<Archivo, String> {
    let mut opciones = OpenOptions::new();
    opciones.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opciones.mode(0o600);
    }
    let mut n = 1;
    loop {
        let nombre = match n {
            1 => format!("{base}.txt"),
            n => format!("{base} ({n}).txt"),
        };
        let ruta = carpeta.join(nombre);
        match opciones.open(&ruta) {
            Ok(archivo) => return Ok(Archivo { archivo, ruta }),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 100 => n += 1,
            Err(e) => return Err(format!("No se pudo crear {}: {e}", ruta.display())),
        }
    }
}

fn en_nombre([ano, mes, dia, hora, minuto, segundo]: [i32; 6]) -> String {
    format!("{ano:04}-{mes:02}-{dia:02}_{hora:02}{minuto:02}{segundo:02}")
}

/// `2026-03-09_140502`, en la hora del equipo.
#[cfg(windows)]
fn fecha_local() -> String {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(hora: *mut [u16; 8]);
    }
    let mut hora = [0; 8];
    // SAFETY: `SYSTEMTIME` son ocho enteros de 16 bits, que es lo que recibe.
    unsafe { GetLocalTime(&raw mut hora) };
    let [ano, mes, _, dia, h, m, s, _] = hora.map(i32::from);
    en_nombre([ano, mes, dia, h, m, s])
}

#[cfg(not(windows))]
fn fecha_local() -> String {
    unsafe extern "C" {
        fn localtime_r(segundos: *const i64, partes: *mut [i32; 32]) -> *mut [i32; 32];
    }
    let segundos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let mut partes = [0; 32];
    // SAFETY: `struct tm` empieza con nueve enteros y no llega a 128 bytes, en Linux ni en macOS.
    unsafe { localtime_r(&raw const segundos, &raw mut partes) };
    let [s, m, h, dia, mes, ano, ..] = partes;
    en_nombre([ano + 1900, mes + 1, dia, h, m, s])
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_nombre_es_valido_y_no_se_escribe_sobre_otro() {
        assert_eq!(nombre_base("ana@web: ~/a/b", "F"), "krust-ana@web_-~_a_b-F");
        assert_eq!(nombre_base("../..", "F"), "krust-F");
        assert_eq!(en_nombre([2026, 3, 9, 14, 5, 2]), "2026-03-09_140502");
        assert!(fecha_local().starts_with("20"));

        let carpeta = std::env::temp_dir().join(format!("krust_salida_{}", std::process::id()));
        std::fs::create_dir_all(&carpeta).unwrap();
        let uno = crear(&carpeta, "x").unwrap();
        let mut dos = crear(&carpeta, "x").unwrap();
        dos.escribir("hola\n").unwrap();
        assert!(uno.ruta.ends_with("x.txt") && dos.ruta.ends_with("x (2).txt"));
        assert_eq!(std::fs::read_to_string(&dos.ruta).unwrap(), "hola\n");
        drop((uno, dos));
        std::fs::remove_dir_all(carpeta).ok();
    }
}
