mod configuracion;
mod interfaz;
mod pty;
mod terminal;

fn main() -> eframe::Result {
    let opciones = eframe::NativeOptions::default();
    eframe::run_native(
        "colmena",
        opciones,
        Box::new(|_cc| Ok(Box::<interfaz::AplicacionColmena>::default())),
    )
}
