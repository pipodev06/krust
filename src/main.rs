mod configuracion;
mod interfaz;
mod pty;
mod terminal;

fn main() -> eframe::Result {
    let opciones = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("colmena")
            .with_inner_size([1200.0, 720.0]),
        ..Default::default()
    };
    eframe::run_native(
        "colmena",
        opciones,
        Box::new(|cc| Ok(Box::new(interfaz::AplicacionColmena::nueva(&cc.egui_ctx)))),
    )
}
