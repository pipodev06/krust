//! Avisos del sistema (los que salen en una esquina de la pantalla). Al hacer clic en uno se va al
//! panel que lo envió.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui;

struct Aviso {
    titulo: String,
    texto: String,
    panel: usize,
}

/// Avisos que se recuerdan.
const MAX_HISTORIAL: usize = 50;
/// Lo que queda en la lista un aviso ya visto, si se quitan con el tiempo.
const DURA_VISTO: Duration = Duration::from_secs(60 * 60);

/// Un aviso ya dado, para la lista de la campana.
#[derive(Clone)]
pub struct Pasado {
    pub id: u64,
    pub titulo: String,
    pub texto: String,
    pub panel: usize,
    /// Nombre que tenía su terminal.
    pub terminal: String,
    pub cuando: Instant,
    /// Lo dio la vigilancia de procesos.
    pub riesgo: Option<Riesgo>,
    /// Su terminal ya se cerró.
    pub sin_terminal: bool,
    visto: bool,
    /// Se descartó o se vieron sus detalles: ya no sale en la franja.
    atendido: bool,
    /// Desde cuándo cuenta el tiempo para quitarlo: al verlo o, si es de riesgo, al atenderlo.
    desde: Option<Instant>,
}

/// El proceso que causó un aviso.
#[derive(Clone)]
pub struct Riesgo {
    pub detalle: String,
    pub programa: String,
    /// Su nombre tal cual, para saber si sigue en marcha. No se muestra.
    pub proceso: String,
    pub pid: u32,
}

impl Pasado {
    fn ver(&mut self) {
        self.visto = true;
        if self.riesgo.is_none() {
            self.desde.get_or_insert_with(Instant::now);
        }
    }

    fn atender(&mut self) {
        self.visto = true;
        self.atendido = true;
        self.desde = Some(Instant::now());
    }

    fn vencido(&self, ahora: Instant) -> bool {
        self.desde
            .is_some_and(|d| ahora.saturating_duration_since(d) >= DURA_VISTO)
    }

    pub fn para_copiar(&self) -> String {
        let mut texto = format!("{}\n{}", self.titulo, self.texto);
        if let Some(r) = &self.riesgo {
            texto += &format!("\n{}\n{} (PID {})", r.detalle, r.programa, r.pid);
        }
        texto
    }
}

/// Los últimos avisos de todas las ventanas, el más reciente primero. No se guardan en disco: un
/// comando puede llevar contraseñas.
static HISTORIAL: Mutex<VecDeque<Pasado>> = Mutex::new(VecDeque::new());
static SIGUIENTE: AtomicU64 = AtomicU64::new(1);

fn historial() -> MutexGuard<'static, VecDeque<Pasado>> {
    HISTORIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Panel del último aviso en el que se hizo clic, hasta que alguien lo atienda.
static CLIC: Mutex<Option<usize>> = Mutex::new(None);
static CONTEXTO: OnceLock<egui::Context> = OnceLock::new();

/// Quita también las marcas invisibles que cambian el orden en que se lee el texto.
fn limpiar(texto: &str, maximo: usize) -> String {
    texto
        .chars()
        .filter(|c| !c.is_control() && !es_marca_de_orden(*c))
        .take(maximo)
        .collect()
}

fn es_marca_de_orden(c: char) -> bool {
    matches!(c, '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Muestra un aviso. El texto puede venir de un programa: se limpia y se corta.
pub fn mostrar(ctx: &egui::Context, titulo: &str, texto: &str, panel: usize) {
    let _ = CONTEXTO.set(ctx.clone());
    sistema::enviar(Aviso {
        titulo: limpiar(titulo, 60),
        texto: limpiar(texto, 200),
        panel,
    });
}

/// Anota un aviso en la lista, se haya mostrado o no.
pub fn anotar(titulo: &str, texto: &str, panel: usize, terminal: &str, riesgo: Option<Riesgo>) {
    let mut historial = historial();
    if historial.len() >= MAX_HISTORIAL {
        // Muchos avisos corrientes no deben llevarse uno de riesgo.
        let sobra = historial.iter().rposition(|a| a.riesgo.is_none());
        historial.remove(sobra.unwrap_or(MAX_HISTORIAL - 1));
    }
    historial.push_front(Pasado {
        id: SIGUIENTE.fetch_add(1, Ordering::Relaxed),
        titulo: limpiar(titulo, 60),
        texto: limpiar(texto, 300),
        panel,
        terminal: limpiar(terminal, 60),
        cuando: Instant::now(),
        riesgo: riesgo.map(|r| Riesgo {
            detalle: limpiar(&r.detalle, 300),
            programa: limpiar(&r.programa, 60),
            proceso: r.proceso,
            pid: r.pid,
        }),
        sin_terminal: false,
        visto: false,
        atendido: false,
        desde: None,
    });
}

pub fn hay_sin_ver() -> bool {
    historial().iter().any(|a| !a.visto)
}

/// Terminales con avisos sin ver, y si alguno es de riesgo.
pub fn sin_ver() -> Vec<(usize, bool)> {
    let historial = historial();
    let sin_ver = historial.iter().filter(|a| !a.visto);
    sin_ver.map(|a| (a.panel, a.riesgo.is_some())).collect()
}

/// Los avisos de esas terminales, que el usuario tiene delante, quedan como vistos. Con `quitar`,
/// salen de la lista, menos los de riesgo.
pub fn marcar_vistos(paneles: &[usize], quitar: bool) {
    let mut historial = historial();
    if quitar {
        historial.retain(|a| a.riesgo.is_some() || !paneles.contains(&a.panel));
    }
    let delante = historial.iter_mut().filter(|a| paneles.contains(&a.panel));
    delante.for_each(Pasado::ver);
}

/// Quita los que se vieron hace más de una hora.
pub fn quitar_vencidos() {
    let ahora = Instant::now();
    historial().retain(|a| !a.vencido(ahora));
}

pub fn quitar(id: u64) {
    historial().retain(|a| a.id != id);
}

/// Los últimos avisos. Con `vistos`, el usuario los tiene delante.
pub fn ver_historial(vistos: bool) -> Vec<Pasado> {
    let mut historial = historial();
    if vistos {
        historial.iter_mut().for_each(Pasado::ver);
    }
    historial.iter().cloned().collect()
}

/// El último aviso de riesgo de esas terminales que no se ha atendido.
pub fn riesgo_pendiente(paneles: &[usize]) -> Option<Pasado> {
    let historial = historial();
    let mut pendientes = historial
        .iter()
        .filter(|a| a.riesgo.is_some() && !a.atendido && paneles.contains(&a.panel));
    pendientes.next().cloned()
}

/// Se abrió o se descartó.
pub fn atender(id: u64) {
    if let Some(aviso) = historial().iter_mut().find(|a| a.id == id) {
        aviso.atender();
    }
}

/// Se cerró esa terminal: sus avisos quedan, pero ya no llevan a ella.
pub fn terminal_cerrada(panel: usize) {
    for aviso in historial().iter_mut().filter(|a| a.panel == panel) {
        aviso.sin_terminal = true;
    }
}

pub fn vaciar_historial() {
    historial().clear();
}

/// Panel al que hay que ir porque se hizo clic en su aviso.
pub fn tomar_clic() -> Option<usize> {
    CLIC.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// Quita el icono que acompaña a los avisos. Se llama al cerrar Krust.
pub fn terminar() {
    sistema::terminar();
}

#[cfg(windows)]
mod sistema {
    //! Con `Shell_NotifyIconW`: un icono en la bandeja que dura lo que el aviso.

    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::{Mutex, PoisonError};

    use super::{Aviso, CLIC, CONTEXTO, egui};

    type Ventana = isize;

    /// `NOTIFYICONDATAW` de la API de Windows.
    #[repr(C)]
    struct Datos {
        tamano: u32,
        ventana: Ventana,
        id: u32,
        campos: u32,
        mensaje: u32,
        icono: isize,
        ayuda: [u16; 128],
        estado: u32,
        mascara: u32,
        texto: [u16; 256],
        version: u32,
        titulo: [u16; 64],
        opciones: u32,
        guid: [u32; 4],
        icono_del_aviso: isize,
    }
    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(size_of::<Datos>() == 976);

    /// `WNDCLASSW`.
    #[repr(C)]
    struct Clase {
        estilo: u32,
        procedimiento: unsafe extern "system" fn(Ventana, u32, usize, isize) -> isize,
        _extra: [i32; 2],
        modulo: isize,
        _icono: isize,
        _cursor: isize,
        _fondo: isize,
        _menu: *const u16,
        nombre: *const u16,
    }

    /// `MSG`.
    #[repr(C)]
    #[derive(Default)]
    struct Mensaje {
        ventana: Ventana,
        mensaje: u32,
        w: usize,
        l: isize,
        hora: u32,
        punto: [i32; 2],
        _privado: u32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterClassW(clase: *const Clase) -> u16;
        fn CreateWindowExW(
            estilo_ex: u32,
            clase: *const u16,
            titulo: *const u16,
            estilo: u32,
            x: i32,
            y: i32,
            ancho: i32,
            alto: i32,
            padre: Ventana,
            menu: isize,
            modulo: isize,
            dato: *const u8,
        ) -> Ventana;
        fn DefWindowProcW(ventana: Ventana, mensaje: u32, w: usize, l: isize) -> isize;
        fn GetMessageW(mensaje: *mut Mensaje, ventana: Ventana, desde: u32, hasta: u32) -> i32;
        fn DispatchMessageW(mensaje: *const Mensaje) -> isize;
        fn PostMessageW(ventana: Ventana, mensaje: u32, w: usize, l: isize) -> i32;
        fn LoadIconW(modulo: isize, nombre: usize) -> isize;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(nombre: *const u16) -> isize;
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn Shell_NotifyIconW(orden: u32, datos: *const Datos) -> i32;
    }

    const SOLO_MENSAJES: Ventana = -3;
    const HAY_AVISOS: u32 = 0x8001;
    const DESDE_EL_ICONO: u32 = 0x8002;
    const CLIC_IZQUIERDO: u32 = 0x0202;
    const AVISO_CERRADO: u32 = 0x0404;
    const CLIC_EN_AVISO: u32 = 0x0405;
    const AGREGAR: u32 = 0;
    const CAMBIAR: u32 = 1;
    const QUITAR: u32 = 2;
    /// Mensaje, icono, ayuda y aviso.
    const TODOS_LOS_CAMPOS: u32 = 0x1 | 0x2 | 0x4 | 0x10;
    /// Con el icono propio, en tamaño grande: sin decirlo, Windows rechaza el aviso.
    const ICONO_PROPIO: u32 = 0x4 | 0x20;
    /// Icono de respaldo del sistema (`IDI_APPLICATION`).
    const ICONO_GENERICO: usize = 32512;

    static COLA: Mutex<Vec<Aviso>> = Mutex::new(Vec::new());
    static VENTANA: AtomicIsize = AtomicIsize::new(0);
    static INICIADO: AtomicBool = AtomicBool::new(false);
    /// Paneles con un icono en la bandeja. Cada uno tiene el suyo: así se sabe de cuál es el aviso en
    /// el que se hizo clic, aunque haya varios esperando turno.
    static CON_ICONO: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());

    pub fn enviar(aviso: Aviso) {
        COLA.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(aviso);
        if !INICIADO.swap(true, Ordering::SeqCst) {
            std::thread::spawn(atender);
            return;
        }
        let ventana = VENTANA.load(Ordering::SeqCst);
        // Si el hilo aún está creando la ventana, leerá la cola al terminar.
        if ventana != 0 {
            // SAFETY: solo deja un mensaje, sin punteros, en la cola de otra ventana.
            unsafe { PostMessageW(ventana, HAY_AVISOS, 0, 0) };
        }
    }

    pub fn terminar() {
        let ventana = VENTANA.load(Ordering::SeqCst);
        if ventana == 0 {
            return;
        }
        let paneles = CON_ICONO
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for panel in paneles {
            quitar_icono(ventana, panel);
        }
    }

    fn datos(ventana: Ventana, panel: usize) -> Datos {
        Datos {
            tamano: size_of::<Datos>() as u32,
            ventana,
            id: panel as u32,
            campos: 0,
            mensaje: DESDE_EL_ICONO,
            icono: 0,
            ayuda: [0; 128],
            estado: 0,
            mascara: 0,
            texto: [0; 256],
            version: 0,
            titulo: [0; 64],
            opciones: ICONO_PROPIO,
            guid: [0; 4],
            icono_del_aviso: 0,
        }
    }

    /// Copia un texto dejando siempre el cero final.
    fn copiar<const N: usize>(texto: &str) -> [u16; N] {
        let mut destino = [0; N];
        let mut usados = 0;
        for letra in texto.chars() {
            let mut par = [0; 2];
            let unidades = letra.encode_utf16(&mut par);
            if usados + unidades.len() >= N {
                break;
            }
            destino[usados..usados + unidades.len()].copy_from_slice(unidades);
            usados += unidades.len();
        }
        destino
    }

    fn quitar_icono(ventana: Ventana, panel: usize) {
        let mut con_icono = CON_ICONO.lock().unwrap_or_else(PoisonError::into_inner);
        if con_icono.remove(&panel) {
            // SAFETY: `Datos` tiene la disposición de `NOTIFYICONDATAW` y lleva su tamaño.
            unsafe { Shell_NotifyIconW(QUITAR, &datos(ventana, panel)) };
        }
    }

    /// Muestra lo que haya en la cola. Windows enseña un aviso a la vez.
    fn vaciar_cola(ventana: Ventana) {
        let avisos = std::mem::take(&mut *COLA.lock().unwrap_or_else(PoisonError::into_inner));
        for aviso in avisos {
            let mut datos = datos(ventana, aviso.panel);
            datos.campos = TODOS_LOS_CAMPOS;
            datos.ayuda = copiar("Krust");
            datos.titulo = copiar(&aviso.titulo);
            datos.texto = copiar(&aviso.texto);
            // SAFETY: el icono sale del propio ejecutable (recurso 1) o del sistema, y `Datos`
            // tiene la disposición de `NOTIFYICONDATAW` y lleva su tamaño.
            unsafe {
                datos.icono = LoadIconW(GetModuleHandleW(std::ptr::null()), 1);
                if datos.icono == 0 {
                    datos.icono = LoadIconW(0, ICONO_GENERICO);
                }
                datos.icono_del_aviso = datos.icono;
                // Se prueban las dos: si el Explorador se reinició, el icono anterior ya no existe.
                if Shell_NotifyIconW(CAMBIAR, &datos) != 0
                    || Shell_NotifyIconW(AGREGAR, &datos) != 0
                {
                    CON_ICONO
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(aviso.panel);
                }
            }
        }
    }

    unsafe extern "system" fn procedimiento(
        ventana: Ventana,
        mensaje: u32,
        w: usize,
        l: isize,
    ) -> isize {
        match mensaje {
            HAY_AVISOS => vaciar_cola(ventana),
            DESDE_EL_ICONO => match l as u32 & 0xffff {
                CLIC_EN_AVISO | CLIC_IZQUIERDO => {
                    // `w` es el identificador del icono, que es el del panel.
                    *CLIC.lock().unwrap_or_else(PoisonError::into_inner) = Some(w);
                    if let Some(ctx) = CONTEXTO.get() {
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                    }
                    quitar_icono(ventana, w);
                }
                AVISO_CERRADO => quitar_icono(ventana, w),
                _ => {}
            },
            // SAFETY: se le pasan los mismos datos que dio el sistema.
            _ => return unsafe { DefWindowProcW(ventana, mensaje, w, l) },
        }
        0
    }

    /// Hilo con la ventana invisible que recibe los clics.
    fn atender() {
        let nombre: [u16; 16] = copiar("krust_avisos");
        // SAFETY: las estructuras tienen la disposición de la API y viven mientras se usan; el
        // procedimiento es una función estática. La ventana es de este hilo, que atiende sus
        // mensajes hasta que termina el programa.
        unsafe {
            let modulo = GetModuleHandleW(std::ptr::null());
            let clase = Clase {
                estilo: 0,
                procedimiento,
                _extra: [0; 2],
                modulo,
                _icono: 0,
                _cursor: 0,
                _fondo: 0,
                _menu: std::ptr::null(),
                nombre: nombre.as_ptr(),
            };
            RegisterClassW(&clase);
            let ventana = CreateWindowExW(
                0,
                nombre.as_ptr(),
                nombre.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                SOLO_MENSAJES,
                0,
                modulo,
                std::ptr::null(),
            );
            if ventana == 0 {
                return;
            }
            VENTANA.store(ventana, Ordering::SeqCst);
            vaciar_cola(ventana);
            let mut mensaje = Mensaje::default();
            while GetMessageW(&mut mensaje, 0, 0, 0) > 0 {
                DispatchMessageW(&mensaje);
            }
        }
    }
}

#[cfg(not(windows))]
mod sistema {
    //! Con el programa que trae cada sistema. No informan del clic.

    use super::Aviso;

    pub fn enviar(aviso: Aviso) {
        let mut orden = if cfg!(target_os = "macos") {
            let mut orden = std::process::Command::new("osascript");
            // El texto va como argumento: dentro del guion se podría escapar de las comillas.
            orden
                .args(["-e", "on run argv"])
                .args([
                    "-e",
                    "display notification (item 2 of argv) with title (item 1 of argv)",
                ])
                .args(["-e", "end run"]);
            orden
        } else {
            let mut orden = std::process::Command::new("notify-send");
            orden.args(["--app-name=Krust", "--"]);
            orden
        };
        // Muchos escritorios de Linux interpretan etiquetas (enlaces, imágenes) en el texto, que puede
        // venir de un programa remoto.
        let texto = if cfg!(target_os = "macos") {
            aviso.texto
        } else {
            aviso
                .texto
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        orden.arg(aviso.titulo).arg(texto);
        let _ = aviso.panel;
        std::thread::spawn(move || {
            // Sin ese programa no hay avisos, y no es un fallo.
            let _ = orden.output();
        });
    }

    pub fn terminar() {}
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_avisos_corrientes_no_desplazan_a_uno_de_riesgo() {
        const PANEL: usize = usize::MAX - 7;
        let riesgo = Riesgo {
            detalle: "orden".to_owned(),
            programa: "p.exe".to_owned(),
            proceso: String::new(),
            pid: 1,
        };
        anotar("Riesgo", "", PANEL, "t", Some(riesgo));
        for _ in 0..MAX_HISTORIAL * 2 {
            anotar("Corriente", "", PANEL, "t", None);
        }
        assert_eq!(historial().len(), MAX_HISTORIAL);
        let aviso = riesgo_pendiente(&[PANEL]).expect("sigue en la lista");
        // Verlo no lo quita de la franja; atenderlo, sí.
        marcar_vistos(&[PANEL], false);
        assert!(riesgo_pendiente(&[PANEL]).is_some());
        let luego = Instant::now() + DURA_VISTO * 2;
        let vencidos = || historial().iter().filter(|a| a.vencido(luego)).count();
        // Los corrientes ya se vieron; el de riesgo espera a que se atienda.
        assert_eq!(vencidos(), MAX_HISTORIAL - 1);
        anotar("Sin ver", "", PANEL, "t", None);
        assert_eq!(vencidos(), MAX_HISTORIAL - 2);
        quitar_vencidos();
        assert_eq!(historial().len(), MAX_HISTORIAL);
        marcar_vistos(&[PANEL], true);
        assert!(riesgo_pendiente(&[PANEL]).is_some());
        assert_eq!(historial().len(), 1);
        atender(aviso.id);
        assert!(riesgo_pendiente(&[PANEL]).is_none());
        assert_eq!(vencidos(), 1);
    }
}
