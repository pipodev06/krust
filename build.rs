//! Incrusta el icono en el ejecutable de Windows.

fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=recursos/icono/krust.ico");
        let mut recursos = winresource::WindowsResource::new();
        recursos.set_icon("recursos/icono/krust.ico");
        recursos.set("ProductName", "Krust");
        recursos.set("FileDescription", "Krust, emulador de terminal");
        recursos.set("OriginalFilename", "krust.exe");
        recursos.set("InternalName", "krust");
        recursos.set("LegalCopyright", "Licencia MIT");
        if let Err(error) = recursos.compile() {
            println!("cargo:warning=No se pudo incrustar el icono: {error}");
        }
    }
}
