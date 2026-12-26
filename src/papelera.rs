//! Mandar archivos a la papelera del sistema. Nunca los borra: si no hay papelera, falla.

use std::path::Path;

#[cfg(windows)]
pub fn enviar(rutas: &[&Path]) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;

    /// `SHFILEOPSTRUCTW` de la API de Windows. En 64 bits va alineada; en 32, compacta.
    #[cfg_attr(target_pointer_width = "64", repr(C))]
    #[cfg_attr(target_pointer_width = "32", repr(C, packed(1)))]
    struct Operacion {
        ventana: isize,
        funcion: u32,
        desde: *const u16,
        hacia: *const u16,
        opciones: u16,
        interrumpida: i32,
        _nombres: *mut core::ffi::c_void,
        _titulo: *const u16,
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHFileOperationW(operacion: *mut Operacion) -> i32;
    }
    const BORRAR: u32 = 3;
    /// Sin progreso ni mensajes de error, con papelera y avisando si algo no cabe en ella.
    const OPCIONES: u16 = 0x0004 | 0x0400 | 0x0040 | 0x0010 | 0x4000;

    if rutas.iter().any(|r| !r.is_absolute()) {
        return Err("Hace falta la ruta completa.".to_owned());
    }
    // Cada ruta termina en cero, y la lista, en otro.
    let mut lista = Vec::new();
    for ruta in rutas {
        lista.extend(ruta.as_os_str().encode_wide().map(|c| {
            if c == u16::from(b'/') {
                u16::from(b'\\')
            } else {
                c
            }
        }));
        lista.push(0);
    }
    lista.push(0);
    let mut operacion = Operacion {
        ventana: 0,
        funcion: BORRAR,
        desde: lista.as_ptr(),
        hacia: std::ptr::null(),
        opciones: OPCIONES,
        interrumpida: 0,
        _nombres: std::ptr::null_mut(),
        _titulo: std::ptr::null(),
    };
    // SAFETY: la estructura y la lista viven hasta que la llamada termina, y la lista acaba en dos
    // ceros.
    let codigo = unsafe { SHFileOperationW(&raw mut operacion) };
    if codigo == 0 && operacion.interrumpida == 0 {
        Ok(())
    } else {
        Err(format!(
            "Windows no pudo mandarlo a la papelera (código {codigo})."
        ))
    }
}

#[cfg(not(windows))]
pub fn enviar(rutas: &[&Path]) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut orden = if cfg!(target_os = "macos") {
        let mut orden = Command::new("osascript");
        orden.args([
            "-e",
            "on run argv",
            "-e",
            "repeat with r in argv",
            "-e",
            "tell application \"Finder\" to delete (POSIX file r as alias)",
            "-e",
            "end repeat",
            "-e",
            "end run",
        ]);
        orden
    } else {
        let mut orden = Command::new("gio");
        orden.args(["trash", "--"]);
        orden
    };
    let salida = orden
        .args(rutas)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("No hay una papelera disponible: {e}"))?;
    if salida.status.success() {
        Ok(())
    } else {
        let error = String::from_utf8_lossy(&salida.stderr);
        Err(format!("No se pudo mandar a la papelera: {}", error.trim()))
    }
}

#[cfg(all(test, windows))]
mod pruebas {
    #[test]
    fn el_archivo_sale_de_su_carpeta_y_uno_que_no_existe_falla() {
        let ruta = std::env::temp_dir().join(format!("krust_papelera_{}.txt", std::process::id()));
        std::fs::write(&ruta, "prueba").unwrap();
        super::enviar(&[&ruta]).unwrap();
        assert!(!ruta.exists());
        assert!(super::enviar(&[&ruta]).is_err());
    }
}
