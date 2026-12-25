//! Bloqueo de enlaces simbólicos heredado. El instalador de la 0.1.0 lo tenía y, al actualizar desde
//! ella, cada Krust se lo pasa al siguiente: en sus terminales fallan programas como pnpm. Solo se
//! quita abriendo Krust desde otro programa que no lo tenga, como el Explorador.

#[cfg(windows)]
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::time::Duration;

/// Si no se logró quitar, no se vuelve a intentar enseguida: se abriría sin parar.
#[cfg(windows)]
const ENTRE_INTENTOS: Duration = Duration::from_secs(60);

#[cfg(windows)]
fn esta_bloqueado() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessMitigationPolicy(
            proceso: isize,
            politica: i32,
            datos: *mut u32,
            tamano: usize,
        ) -> i32;
    }
    /// `ProcessRedirectionTrustPolicy`. Los Windows que no la conocen contestan con un error.
    const CONFIANZA_EN_ENLACES: i32 = 16;
    const SE_IMPONE: u32 = 1;
    let mut datos = 0;
    // SAFETY: `datos` mide lo que se indica y vive durante la llamada; el identificador del propio
    // proceso no hay que cerrarlo.
    let leido = unsafe {
        GetProcessMitigationPolicy(
            GetCurrentProcess(),
            CONFIANZA_EN_ENLACES,
            &raw mut datos,
            size_of::<u32>(),
        )
    };
    leido != 0 && datos & SE_IMPONE != 0
}

#[cfg(windows)]
fn se_intento_hace_poco(marca: &Path) -> bool {
    std::fs::metadata(marca)
        .and_then(|m| m.modified())
        .is_ok_and(|cuando| cuando.elapsed().is_ok_and(|hace| hace < ENTRE_INTENTOS))
}

/// Vuelve a abrir Krust desde el Explorador si heredó el bloqueo. Con `true`, este debe terminar.
#[cfg(windows)]
pub fn reabrir_sin_el() -> bool {
    // El Explorador no pasa variables: el nuevo no usaría esa configuración.
    if std::env::var_os("KRUST_CONFIG").is_some() || !esta_bloqueado() {
        return false;
    }
    let marca: PathBuf = std::env::temp_dir().join("krust-reabierto");
    // Sin la marca no se sabría que ya se intentó.
    if se_intento_hace_poco(&marca) || std::fs::write(&marca, "").is_err() {
        return false;
    }
    let explorador = std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("explorer.exe"));
    let (Some(explorador), Ok(krust)) = (explorador, std::env::current_exe()) else {
        return false;
    };
    std::process::Command::new(explorador)
        .arg(krust)
        .spawn()
        .is_ok()
}

#[cfg(not(windows))]
pub fn reabrir_sin_el() -> bool {
    false
}

#[cfg(all(test, windows))]
mod pruebas {
    use super::*;

    #[test]
    fn no_se_reabre_dos_veces_seguidas() {
        let marca = std::env::temp_dir().join(format!("krust-marca-{}", std::process::id()));
        assert!(!se_intento_hace_poco(&marca));
        std::fs::write(&marca, "").unwrap();
        assert!(se_intento_hace_poco(&marca));
        std::fs::remove_file(&marca).unwrap();
    }
}
