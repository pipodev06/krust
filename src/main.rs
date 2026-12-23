// Sin esto, al abrir Krust desde el Explorador aparece además una ventana de consola.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod argumentos;
mod configuracion;
mod interfaz;
mod pty;
mod registro;
mod sesion;
mod terminal;

use argumentos::Peticion;

fn main() -> eframe::Result {
    registro::activar();
    let actual = std::env::current_dir().unwrap_or_default();
    let lista = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned());
    let argumentos = match argumentos::interpretar(lista, &actual) {
        Peticion::Abrir(argumentos) => argumentos,
        Peticion::Version => {
            imprimir(concat!("krust ", env!("CARGO_PKG_VERSION")));
            return Ok(());
        }
        Peticion::Ayuda => {
            imprimir(argumentos::AYUDA);
            return Ok(());
        }
    };
    let primera_vez = configuracion::Configuracion::ruta().is_some_and(|r| !r.exists());
    let (configuracion, mut aviso) = configuracion::Configuracion::cargar();
    // Con una carpeta o un perfil concretos se abre solo eso, sin tocar la sesión guardada.
    let guardian = if argumentos.explicito {
        None
    } else {
        sesion::Guardian::tomar()
    };
    let mut anterior = None;
    if configuracion.restaurar_sesion
        && let Some(guardian) = &guardian
    {
        match guardian.leer() {
            Ok(sesion) => anterior = sesion,
            Err(error) => aviso = aviso.or(Some(error)),
        }
    }
    let ventana = anterior
        .as_ref()
        .map(|s| s.ventana.clone())
        .unwrap_or_default();
    let inicio = interfaz::Inicio {
        configuracion,
        aviso,
        argumentos,
        guardian,
        anterior,
        primera_vez,
    };
    let opciones = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Krust")
            .with_icon(eframe::egui::IconData {
                rgba: include_bytes!("../recursos/icono/ventana_256.rgba").to_vec(),
                width: 256,
                height: 256,
            })
            .with_inner_size([ventana.ancho, ventana.alto])
            .with_maximized(ventana.maximizada)
            .with_min_inner_size([480.0, 240.0])
            // La barra de pestañas hace de barra de título.
            .with_decorations(false),
        ..Default::default()
    };
    eframe::run_native(
        "Krust",
        opciones,
        Box::new(|cc| {
            Ok(Box::new(interfaz::AplicacionKrust::nueva(
                &cc.egui_ctx,
                inicio,
            )))
        }),
    )
}

/// Escribe en la terminal desde la que se llamó a Krust.
fn imprimir(texto: &str) {
    use std::io::Write;
    #[cfg(windows)]
    conectar_consola();
    // Sin terminal ni redirección no hay dónde escribir, y no es un fallo.
    let _ = writeln!(std::io::stdout(), "{texto}");
}

/// En Windows Krust no tiene consola propia: usa la del programa que lo llamó, si la hay.
#[cfg(windows)]
fn conectar_consola() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(proceso: u32) -> i32;
    }
    const PROCESO_PADRE: u32 = u32::MAX;
    // SAFETY: la función solo recibe un número y no toca memoria de Rust. Si falla (no hay
    // consola, o la salida ya está redirigida) todo sigue como estaba.
    unsafe {
        AttachConsole(PROCESO_PADRE);
    }
}
