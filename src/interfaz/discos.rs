//! Discos de este equipo, para cambiar de uno a otro en el explorador.

use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
// En los demás sistemas no se listan discos.
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Tipo {
    Fijo,
    Extraible,
    Red,
    Optico,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Disco {
    pub ruta: PathBuf,
    /// Etiqueta que le puso el usuario; vacía si no tiene o no se consultó.
    pub nombre: String,
    pub tipo: Tipo,
    /// Bytes libres. Solo de los fijos: preguntar por los demás puede tardar o enviar credenciales.
    pub libre: Option<u64>,
}

impl Disco {
    /// «Datos (D:)», o «D:» si no tiene nombre.
    pub fn titulo(&self) -> String {
        let letra = self.ruta.to_string_lossy();
        let letra = letra.trim_end_matches(['\\', '/']);
        if self.nombre.is_empty() {
            letra.to_owned()
        } else {
            format!("{} ({letra})", self.nombre)
        }
    }
}

/// Hay más de una raíz entre las que elegir: en los demás sistemas todo cuelga de `/`.
pub const HAY_VARIOS: bool = cfg!(windows);

#[cfg(windows)]
pub fn listar() -> Vec<Disco> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(raiz: *const u16) -> u32;
        fn GetVolumeInformationW(
            raiz: *const u16,
            nombre: *mut u16,
            largo: u32,
            serie: *mut u32,
            componente: *mut u32,
            opciones: *mut u32,
            sistema: *mut u16,
            largo_sistema: u32,
        ) -> i32;
        fn GetDiskFreeSpaceExW(
            raiz: *const u16,
            libre_para_el_usuario: *mut u64,
            total: *mut u64,
            libre: *mut u64,
        ) -> i32;
    }
    // SAFETY: no recibe nada; devuelve un bit por letra.
    let letras = unsafe { GetLogicalDrives() };
    let mut discos = Vec::new();
    for (n, letra) in ('A'..='Z').enumerate() {
        if letras & (1 << n) == 0 {
            continue;
        }
        let ruta = format!("{letra}:\\");
        let raiz: Vec<u16> = ruta.encode_utf16().chain([0]).collect();
        // SAFETY: `raiz` termina en cero y vive durante la llamada, que no consulta el disco.
        let tipo = match unsafe { GetDriveTypeW(raiz.as_ptr()) } {
            2 => Tipo::Extraible,
            3 | 6 => Tipo::Fijo,
            4 => Tipo::Red,
            5 => Tipo::Optico,
            _ => continue,
        };
        let (mut nombre, mut libre) = (String::new(), None);
        if tipo == Tipo::Fijo {
            let nulo = std::ptr::null_mut();
            let mut texto = [0u16; 261];
            // SAFETY: `texto` tiene el largo que se indica y lo que no se necesita va nulo, que la
            // función admite.
            let leido = unsafe {
                GetVolumeInformationW(
                    raiz.as_ptr(),
                    texto.as_mut_ptr(),
                    texto.len() as u32,
                    nulo,
                    nulo,
                    nulo,
                    std::ptr::null_mut(),
                    0,
                )
            };
            if leido != 0 {
                let largo = texto.iter().position(|c| *c == 0).unwrap_or(0);
                nombre = String::from_utf16_lossy(&texto[..largo]);
            }
            let mut bytes = 0u64;
            let nulo = std::ptr::null_mut();
            // SAFETY: `bytes` es donde se escribe el resultado y los otros dos se admiten nulos.
            if unsafe { GetDiskFreeSpaceExW(raiz.as_ptr(), &mut bytes, nulo, nulo) } != 0 {
                libre = Some(bytes);
            }
        }
        discos.push(Disco {
            ruta: ruta.into(),
            nombre,
            tipo,
            libre,
        });
    }
    discos
}

#[cfg(not(windows))]
pub fn listar() -> Vec<Disco> {
    Vec::new()
}

/// Windows lo marca a la vez como oculto y del sistema, como `pagefile.sys` o `$Recycle.Bin`.
#[cfg(windows)]
pub fn es_del_sistema(entrada: &std::fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const OCULTO_Y_DE_SISTEMA: u32 = 0x2 | 0x4;
    entrada
        .metadata()
        .is_ok_and(|m| m.file_attributes() & OCULTO_Y_DE_SISTEMA == OCULTO_Y_DE_SISTEMA)
}

#[cfg(not(windows))]
pub fn es_del_sistema(_: &std::fs::DirEntry) -> bool {
    false
}

#[cfg(all(test, windows))]
mod pruebas {
    use super::*;

    #[test]
    fn lista_el_disco_del_sistema_con_su_espacio() {
        let letra = std::env::var("SystemDrive").unwrap();
        let discos = listar();
        let disco = discos
            .iter()
            .find(|d| d.ruta.to_string_lossy().starts_with(&letra))
            .unwrap();
        assert_eq!(disco.tipo, Tipo::Fijo);
        assert!(disco.libre.is_some());
        assert!(disco.titulo().contains(&letra));
    }
}
