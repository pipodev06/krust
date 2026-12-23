// Sin esto, al abrir Krust desde el Explorador aparece además una ventana de consola.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod configuracion;
mod interfaz;
mod pty;
mod registro;
mod terminal;

fn main() -> eframe::Result {
    registro::activar();
    let opciones = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Krust")
            .with_icon(eframe::egui::IconData {
                rgba: include_bytes!("../recursos/icono/ventana_256.rgba").to_vec(),
                width: 256,
                height: 256,
            })
            .with_inner_size([1200.0, 720.0])
            .with_min_inner_size([480.0, 240.0])
            // La barra de pestañas hace de barra de título.
            .with_decorations(false),
        ..Default::default()
    };
    eframe::run_native(
        "Krust",
        opciones,
        Box::new(|cc| Ok(Box::new(interfaz::AplicacionKrust::nueva(&cc.egui_ctx)))),
    )
}
