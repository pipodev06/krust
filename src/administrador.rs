//! Krust con permisos de administrador. Va siempre en una ventana aparte: en una sin permisos,
//! cualquier otro programa podría escribir en la terminal que sí los tiene.

use std::sync::LazyLock;

/// Si este Krust, y lo que se abra en él, tiene permisos de administrador.
pub fn es_administrador() -> bool {
    static LO_ES: LazyLock<bool> = LazyLock::new(sistema::es_administrador);
    *LO_ES
}

/// Se puede abrir una ventana con más permisos que esta.
pub fn se_ofrece() -> bool {
    cfg!(all(windows, target_pointer_width = "64")) && !es_administrador()
}

/// Abre otro Krust con permisos, después del aviso de Windows. Espera a que se responda: se llama
/// desde otro hilo.
pub fn abrir_krust(carpeta: Option<&str>, perfil: &str) -> Result<(), String> {
    let krust = std::env::current_exe().map_err(|e| format!("No se encontró Krust: {e}"))?;
    // Con una carpeta no toca la sesión guardada, que es de la ventana normal.
    let personal = std::env::home_dir().map(|c| c.to_string_lossy().into_owned());
    let carpeta = carpeta.map(str::to_owned).or(personal);
    let argumentos = argumentos(carpeta.as_deref(), perfil);
    sistema::elevar(&krust, &argumentos, true, std::time::Duration::ZERO)
}

fn argumentos(carpeta: Option<&str>, perfil: &str) -> String {
    let mut partes = Vec::new();
    if !perfil.is_empty() {
        partes.push("--perfil".to_owned());
        partes.push(entre_comillas(perfil));
    }
    partes.extend(carpeta.map(entre_comillas));
    partes.join(" ")
}

/// Un argumento como lo separa Windows: las barras solo se duplican antes de una comilla.
fn entre_comillas(texto: &str) -> String {
    let mut salida = String::from("\"");
    let mut barras = 0;
    for c in texto.chars() {
        match c {
            '\\' => barras += 1,
            '"' => {
                salida.push_str(&"\\".repeat(barras + 1));
                barras = 0;
            }
            _ => barras = 0,
        }
        salida.push(c);
    }
    salida.push_str(&"\\".repeat(barras));
    salida.push('"');
    salida
}

/// La salida de un comando dice que le faltan permisos de administrador.
pub fn lo_pide(salida: &str) -> bool {
    const FRASES: [&str; 12] = [
        "como administrador",
        "permisos de administrador",
        "privilegios de administrador",
        "derechos de administrador",
        "requiere elevación",
        "acceso denegado",
        "as administrator",
        "as an administrator",
        "administrator privileges",
        "administrator rights",
        "requires elevation",
        "access is denied",
    ];
    // Un mensaje largo puede estar partido en varias filas.
    let palabras: Vec<&str> = salida.split_whitespace().collect();
    let salida = palabras.join(" ").to_lowercase();
    FRASES.iter().any(|f| salida.contains(f))
}

#[cfg(all(windows, target_pointer_width = "64"))]
pub use sistema::elevar;

#[cfg(all(windows, target_pointer_width = "64"))]
mod sistema {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::time::Duration;

    /// `SHELLEXECUTEINFOW`.
    #[repr(C)]
    struct Lanzamiento {
        tamano: u32,
        opciones: u32,
        ventana: isize,
        verbo: *const u16,
        programa: *const u16,
        argumentos: *const u16,
        carpeta: *const u16,
        mostrar: i32,
        _instancia: isize,
        _lista: isize,
        _clase: isize,
        _registro: isize,
        _tecla: u32,
        _icono: isize,
        proceso: isize,
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteExW(lanzamiento: *mut Lanzamiento) -> i32;
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reservado: *const u8, modo: u32) -> i32;
        fn CoUninitialize();
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetForegroundWindow() -> isize;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn WaitForSingleObject(objeto: isize, milisegundos: u32) -> u32;
        fn CloseHandle(objeto: isize) -> i32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(proceso: isize, permiso: u32, credencial: *mut isize) -> i32;
        fn GetTokenInformation(
            credencial: isize,
            clase: i32,
            datos: *mut u32,
            tamano: u32,
            escrito: *mut u32,
        ) -> i32;
    }

    pub fn es_administrador() -> bool {
        const CONSULTAR: u32 = 0x8;
        const ELEVACION: i32 = 20;
        let (mut credencial, mut elevado, mut escrito) = (0, 0u32, 0);
        // SAFETY: las variables son propias y `elevado` mide lo que se indica; la credencial se
        // cierra una vez, y solo si se abrió.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), CONSULTAR, &mut credencial) == 0 {
                return false;
            }
            let tamano = size_of::<u32>() as u32;
            let leido =
                GetTokenInformation(credencial, ELEVACION, &mut elevado, tamano, &mut escrito);
            CloseHandle(credencial);
            leido != 0 && elevado != 0
        }
    }

    /// Lanza un programa con el permiso que el usuario acepte en el aviso de Windows, y espera a que
    /// termine hasta `esperar`.
    pub fn elevar(
        programa: &Path,
        argumentos: &str,
        a_la_vista: bool,
        esperar: Duration,
    ) -> Result<(), String> {
        const CANCELADO: i32 = 1223;
        // Deja el proceso abierto, espera a que el lanzamiento acabe y no muestra errores.
        const OPCIONES: u32 = 0x40 | 0x100 | 0x400;
        const HILO_PROPIO: u32 = 0x2;
        let con_cero = |texto: &str| texto.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let programa: Vec<u16> = programa.as_os_str().encode_wide().chain([0]).collect();
        let verbo = con_cero("runas");
        let argumentos = con_cero(argumentos);
        // SAFETY: los textos terminan en cero y viven hasta el final; la estructura tiene la forma y
        // el tamaño que espera Windows; COM se cierra solo si se abrió aquí, y el proceso lanzado se
        // comprueba y se cierra una vez.
        unsafe {
            let mut lanzamiento = Lanzamiento {
                tamano: size_of::<Lanzamiento>() as u32,
                opciones: OPCIONES,
                ventana: GetForegroundWindow(),
                verbo: verbo.as_ptr(),
                programa: programa.as_ptr(),
                argumentos: argumentos.as_ptr(),
                carpeta: std::ptr::null(),
                mostrar: i32::from(a_la_vista),
                _instancia: 0,
                _lista: 0,
                _clase: 0,
                _registro: 0,
                _tecla: 0,
                _icono: 0,
                proceso: 0,
            };
            let com = CoInitializeEx(std::ptr::null(), HILO_PROPIO) >= 0;
            let lanzado = ShellExecuteExW(&mut lanzamiento) != 0;
            let error = std::io::Error::last_os_error();
            if com {
                CoUninitialize();
            }
            if !lanzado || lanzamiento.proceso == 0 {
                return Err(match error.raw_os_error() {
                    Some(CANCELADO) => "No se dio el permiso de administrador.".to_owned(),
                    _ => format!("No se pudo pedir el permiso de administrador: {error}"),
                });
            }
            WaitForSingleObject(lanzamiento.proceso, esperar.as_millis() as u32);
            CloseHandle(lanzamiento.proceso);
        }
        Ok(())
    }
}

#[cfg(not(all(windows, target_pointer_width = "64")))]
mod sistema {
    pub fn es_administrador() -> bool {
        false
    }

    /// Solo se ofrece en Windows.
    pub fn elevar(
        _programa: &std::path::Path,
        _argumentos: &str,
        _a_la_vista: bool,
        _esperar: std::time::Duration,
    ) -> Result<(), String> {
        Err("Solo se puede en Windows.".to_owned())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_argumentos_llegan_enteros() {
        assert_eq!(
            argumentos(Some(r"C:\Mis cosas"), "Git Bash"),
            r#"--perfil "Git Bash" "C:\Mis cosas""#
        );
        // Sin duplicar la última barra, la comilla quedaría dentro del argumento.
        assert_eq!(argumentos(Some(r"C:\"), ""), r#""C:\\""#);
        assert_eq!(entre_comillas(r#"a" --b \"c"#), r#""a\" --b \\\"c""#);
    }

    #[test]
    fn reconoce_los_mensajes_que_piden_permisos() {
        assert!(lo_pide(
            "Exception:\n  17 | throw 'Abre PowerShell como\nadministrador y repite la orden.'"
        ));
        assert!(lo_pide("The requested operation requires elevation."));
        assert!(!lo_pide("Permission denied (publickey)."));
        assert!(!lo_pide("s: El término no se reconoce"));
    }
}
