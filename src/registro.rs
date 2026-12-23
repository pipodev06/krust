//! Registro de cierres inesperados. En Windows la aplicación no tiene consola, así que sin este
//! archivo un fallo no dejaría rastro.

use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::configuracion::Configuracion;

/// Tamaño a partir del cual el registro empieza de cero.
const LIMITE: u64 = 256 * 1024;

/// Ruta del registro, junto a `config.toml`.
fn ruta() -> Option<PathBuf> {
    Some(Configuracion::ruta()?.parent()?.join("errores.log"))
}

/// Desde aquí, cada fallo inesperado se anota además de mostrarse en la consola, si la hay.
pub fn activar() {
    let anterior = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |informacion| {
        anotar(&informacion.to_string());
        anterior(informacion);
    }));
}

/// Agrega una entrada al registro. Si no se puede escribir, no hay a quién avisar: se ignora.
pub fn anotar(mensaje: &str) {
    let Some(ruta) = ruta() else {
        return;
    };
    if let Some(carpeta) = ruta.parent() {
        let _ = std::fs::create_dir_all(carpeta);
    }
    let lleno = std::fs::metadata(&ruta).is_ok_and(|m| m.len() > LIMITE);
    let archivo = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(!lleno)
        .truncate(lleno)
        .open(&ruta);
    if let Ok(mut archivo) = archivo {
        let segundos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let _ = writeln!(
            archivo,
            "[{}] krust {}: {mensaje}\n",
            fecha_utc(segundos),
            env!("CARGO_PKG_VERSION")
        );
    }
}

/// `AAAA-MM-DD hh:mm:ss UTC` a partir de los segundos desde 1970.
fn fecha_utc(segundos: u64) -> String {
    let (dias, resto) = (segundos / 86_400, segundos % 86_400);
    // Calendario civil contado desde el 1 de marzo del año 0, para que el día bisiesto quede al final.
    let z = dias + 719_468;
    let era = z / 146_097;
    let dia_de_era = z % 146_097;
    let anio_de_era =
        (dia_de_era - dia_de_era / 1_460 + dia_de_era / 36_524 - dia_de_era / 146_096) / 365;
    let dia_de_anio = dia_de_era - (365 * anio_de_era + anio_de_era / 4 - anio_de_era / 100);
    let m = (5 * dia_de_anio + 2) / 153;
    let dia = dia_de_anio - (153 * m + 2) / 5 + 1;
    let mes = if m < 10 { m + 3 } else { m - 9 };
    let anio = anio_de_era + era * 400 + u64::from(mes <= 2);
    format!(
        "{anio:04}-{mes:02}-{dia:02} {:02}:{:02}:{:02} UTC",
        resto / 3_600,
        resto % 3_600 / 60,
        resto % 60
    )
}

#[cfg(test)]
mod pruebas {
    use super::fecha_utc;

    #[test]
    fn la_fecha_respeta_los_bisiestos() {
        assert_eq!(fecha_utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(fecha_utc(951_782_399), "2000-02-28 23:59:59 UTC");
        assert_eq!(fecha_utc(951_782_400), "2000-02-29 00:00:00 UTC");
        assert_eq!(fecha_utc(1_735_689_599), "2024-12-31 23:59:59 UTC");
    }
}
