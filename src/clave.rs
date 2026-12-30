//! Contraseñas que el usuario pide recordar. Las guarda Windows, cifradas con su cuenta, en el
//! Administrador de credenciales: nunca van en los archivos de Krust.

/// Este sistema puede guardarlas.
pub const SE_PUEDE: bool = cfg!(windows);

pub use sistema::{guardar, leer, quitar};

#[cfg(windows)]
mod sistema {
    use std::ptr::{null, null_mut};

    /// `CREDENTIALW`.
    #[repr(C)]
    struct Credencial {
        opciones: u32,
        tipo: u32,
        nombre: *const u16,
        comentario: *const u16,
        escrita: [u32; 2],
        tamano: u32,
        datos: *const u8,
        duracion: u32,
        cuantos_atributos: u32,
        atributos: *const u8,
        alias: *const u16,
        usuario: *const u16,
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn CredWriteW(credencial: *const Credencial, opciones: u32) -> i32;
        fn CredReadW(
            nombre: *const u16,
            tipo: u32,
            opciones: u32,
            credencial: *mut *mut Credencial,
        ) -> i32;
        fn CredDeleteW(nombre: *const u16, tipo: u32, opciones: u32) -> i32;
        fn CredFree(memoria: *mut Credencial);
    }

    const GENERICA: u32 = 1;
    /// Solo en este equipo: no viaja con un perfil de red.
    const DE_ESTE_EQUIPO: u32 = 2;

    fn con_cero(texto: &str) -> Vec<u16> {
        texto.encode_utf16().chain([0]).collect()
    }

    pub fn guardar(nombre: &str, usuario: &str, clave: &str) -> Result<(), String> {
        let (nombre, usuario) = (con_cero(nombre), con_cero(usuario));
        let credencial = Credencial {
            opciones: 0,
            tipo: GENERICA,
            nombre: nombre.as_ptr(),
            comentario: null(),
            escrita: [0; 2],
            tamano: clave.len() as u32,
            datos: clave.as_ptr(),
            duracion: DE_ESTE_EQUIPO,
            cuantos_atributos: 0,
            atributos: null(),
            alias: null(),
            usuario: usuario.as_ptr(),
        };
        // SAFETY: los textos terminan en cero y, como la clave, viven hasta el final de la llamada.
        if unsafe { CredWriteW(&raw const credencial, 0) } != 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        Err(format!("Windows no pudo guardar la contraseña: {error}"))
    }

    pub fn leer(nombre: &str) -> Option<String> {
        let nombre = con_cero(nombre);
        let mut credencial = null_mut();
        // SAFETY: si la llamada sale bien, `credencial` apunta a una estructura válida con `tamano`
        // bytes en `datos`; se copian antes de liberarla, una sola vez.
        unsafe {
            if CredReadW(nombre.as_ptr(), GENERICA, 0, &raw mut credencial) == 0 {
                return None;
            }
            let leida = &*credencial;
            let datos = if leida.datos.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(leida.datos, leida.tamano as usize).to_vec()
            };
            CredFree(credencial);
            String::from_utf8(datos).ok()
        }
    }

    pub fn quitar(nombre: &str) {
        let nombre = con_cero(nombre);
        // SAFETY: el nombre termina en cero. Si no existe, no hace nada.
        unsafe {
            CredDeleteW(nombre.as_ptr(), GENERICA, 0);
        }
    }
}

#[cfg(not(windows))]
mod sistema {
    pub fn guardar(_nombre: &str, _usuario: &str, _clave: &str) -> Result<(), String> {
        Err("En este sistema Krust no guarda contraseñas.".to_owned())
    }

    pub fn leer(_nombre: &str) -> Option<String> {
        None
    }

    pub fn quitar(_nombre: &str) {}
}

#[cfg(all(test, windows))]
mod pruebas {
    use super::*;

    #[test]
    fn se_guarda_se_lee_y_se_quita() {
        let nombre = format!("Krust/prueba/{}", std::process::id());
        assert_eq!(leer(&nombre), None);
        guardar(&nombre, "ana", "cláve \"rara\"").unwrap();
        assert_eq!(leer(&nombre).as_deref(), Some("cláve \"rara\""));
        guardar(&nombre, "ana", "otra").unwrap();
        assert_eq!(leer(&nombre).as_deref(), Some("otra"));
        quitar(&nombre);
        assert_eq!(leer(&nombre), None);
    }
}
