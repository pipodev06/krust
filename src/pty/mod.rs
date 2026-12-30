//! Conexión con el shell mediante un pseudoterminal (ConPTY en Windows, PTY en Unix), con un
//! servidor telnet o con un puerto serie.
//!
//! La lectura corre en un hilo aparte y entrega los bytes por un canal; la
//! grilla nunca se comparte entre hilos: la modifica solo el hilo de la interfaz.

mod acceso;
mod conexion;
mod telnet;

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};

pub use acceso::Acceso;
use conexion::EnlaceTelnet;
pub use conexion::{probar_telnet, puertos_serie};

/// Tamaño de lectura desde el que se considera una ráfaga de salida (un `cat` grande).
const RAFAGA: usize = 1_024;

/// Trozos de salida que esperan a la interfaz, como mucho (de hasta 64 KiB cada uno).
const COLA: usize = 64;
/// Envíos en espera hacia el programa: teclas, pegados y respuestas de la terminal.
const COLA_DE_ESCRITURA: usize = 1024;

/// Con qué prisa tiene que leer la interfaz lo que acaba de llegar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Prisa {
    Normal,
    /// Llega mucha salida seguida: no hace falta dibujar cada trozo.
    Rafaga,
    /// El programa está detenido hasta que se lea: la cola se llenó o espera una respuesta.
    Urgente,
}

/// El trozo termina con una consulta que la terminal debe contestar (posición del cursor o
/// atributos): quien la hace no sigue hasta recibir la respuesta.
fn espera_respuesta(trozo: &[u8]) -> bool {
    [&b"\x1b[6n"[..], b"\x1b[c", b"\x1b[0c", b"\x1b[5n"]
        .iter()
        .any(|consulta| trozo.ends_with(consulta))
}

/// Lo que el hilo lector le informa a la interfaz.
pub enum EventoPty {
    Datos(Vec<u8>),
    /// El proceso terminó; trae su código de salida si se pudo leer.
    Terminado(Option<u32>),
}

/// Lleva a la interfaz lo que lee un hilo y la despierta.
#[derive(Clone)]
struct Entrega {
    emisor: SyncSender<EventoPty>,
    al_recibir: Arc<dyn Fn(Prisa) + Send + Sync>,
    ultimo_aviso: Option<Instant>,
}

impl Entrega {
    fn nueva(emisor: SyncSender<EventoPty>, al_recibir: Arc<dyn Fn(Prisa) + Send + Sync>) -> Self {
        Self {
            emisor,
            al_recibir,
            ultimo_aviso: None,
        }
    }

    /// Con la cola llena espera a que la interfaz lea. `false` si el panel ya no existe.
    fn datos(&mut self, bytes: &[u8]) -> bool {
        match self.emisor.try_send(EventoPty::Datos(bytes.to_vec())) {
            Ok(()) => {}
            Err(TrySendError::Full(datos)) => {
                (self.al_recibir)(Prisa::Urgente);
                if self.emisor.send(datos).is_err() {
                    return false;
                }
            }
            Err(TrySendError::Disconnected(_)) => return false,
        }
        // Trozos seguidos con pocos milisegundos de diferencia son una ráfaga aunque
        // sean pequeños (ConPTY entrega la salida masiva en muchos trozos chicos).
        let seguido = |antes: Instant| antes.elapsed() < Duration::from_millis(20);
        let rafaga = bytes.len() >= RAFAGA || self.ultimo_aviso.is_some_and(seguido);
        self.ultimo_aviso = Some(Instant::now());
        (self.al_recibir)(match (espera_respuesta(bytes), rafaga) {
            (true, _) => Prisa::Urgente,
            (false, true) => Prisa::Rafaga,
            (false, false) => Prisa::Normal,
        });
        true
    }

    /// Como `datos`, pero con la cola llena los descarta en vez de esperar.
    fn intentar(&self, bytes: Vec<u8>) {
        if self.emisor.try_send(EventoPty::Datos(bytes)).is_ok() {
            (self.al_recibir)(Prisa::Normal);
        }
    }

    fn terminar(&self, codigo: Option<u32>) {
        let _ = self.emisor.send(EventoPty::Terminado(codigo));
        (self.al_recibir)(Prisa::Normal);
    }
}

/// Lo que hay al otro lado de la terminal.
enum Extremo {
    Proceso {
        maestro: Box<dyn MasterPty + Send>,
        matador: Box<dyn ChildKiller + Send + Sync>,
    },
    Telnet(Arc<EnlaceTelnet>),
    Serie,
}

pub struct SesionPty {
    extremo: Extremo,
    /// Canal hacia el hilo que escribe en el shell: así un pegado grande no bloquea la ventana.
    escritor: SyncSender<Vec<u8>>,
    pub receptor: Receiver<EventoPty>,
    pid: Option<u32>,
}

/// Ejecutable y argumentos, sin el programa, del `ssh` que se lanzó a mano en el shell `raiz`. No
/// cuenta el que abre otro programa, como `git`.
fn ssh_de(raiz: u32) -> Option<(u32, String, Vec<String>)> {
    if cfg!(target_os = "macos") {
        // Ahí los argumentos se leen sin saber dónde acaba cada uno: podría salir otro servidor.
        return None;
    }
    let procesos = procesos_del_sistema();
    let mut suyos = procesos.iter().filter(|p| {
        let nombre = p.nombre.to_lowercase();
        p.padre == raiz && matches!(nombre.as_str(), "ssh" | "ssh.exe")
    });
    let (Some(ssh), None) = (suyos.next(), suyos.next()) else {
        return None;
    };
    let (ruta, mut argumentos) = detalle_de_proceso(ssh.pid)?;
    let programa = if ruta.is_empty() {
        "ssh".to_owned()
    } else {
        ruta
    };
    let argumentos = argumentos.split_off(argumentos.len().min(1));
    Some((ssh.pid, programa, argumentos))
}

/// Programas que cuelgan directamente de cada uno de los procesos indicados (los shells),
/// sin contar los auxiliares de la consola. Una sola consulta al sistema para todos.
/// Si falla, devuelve vacío.
pub fn programas_hijos(pids: &[u32]) -> HashMap<u32, Vec<String>> {
    if pids.is_empty() {
        return HashMap::new();
    }
    programas_entre(&procesos_del_sistema(), pids)
}

/// El programa de cada panel y todos los que cuelgan de él, del más cercano al más lejano: un agente
/// suele correr dentro de `node` o de otro lanzador, o ser el programa del perfil. No incluye los
/// que ya no existen; si la consulta falla, devuelve vacío.
///
/// Con `vistos`, trae también lo que se lanzó desde el examen que lo devolvió.
pub fn examinar(pids: &[u32], vistos: Option<HashSet<u32>>) -> Examen {
    let mut examen = Examen::default();
    if pids.is_empty() {
        return examen;
    }
    let procesos = procesos_del_sistema();
    for &raiz in pids {
        let Some(dentro) = programa_y_descendientes(&procesos, raiz) else {
            continue;
        };
        if let Some(vistos) = &vistos {
            // El primero es el programa del perfil, que lo eligió el usuario.
            for proceso in &dentro[1..] {
                examen.vistos.insert(proceso.pid);
                if !vistos.contains(&proceso.pid)
                    && let Some((ruta, argumentos)) = detalle_de_proceso(proceso.pid)
                {
                    examen.nuevos.push(Lanzado {
                        raiz,
                        pid: proceso.pid,
                        nombre: proceso.nombre.clone(),
                        ruta,
                        argumentos,
                    });
                }
            }
        }
        let nombres = dentro.iter().map(|p| p.nombre.clone()).collect();
        examen.programas.insert(raiz, nombres);
    }
    examen
}

/// Si cada uno de esos procesos sigue en marcha. Se compara también el nombre: el sistema reutiliza
/// los números de los que terminan. `None` si no se pudo consultar.
pub fn siguen_en_marcha(buscados: &[(u32, String)]) -> Option<HashMap<u32, bool>> {
    let procesos = procesos_del_sistema();
    if procesos.is_empty() {
        return None;
    }
    let vivo = |(pid, nombre): &(u32, String)| {
        let sigue = procesos
            .iter()
            .any(|p| p.pid == *pid && p.nombre == *nombre);
        (*pid, sigue)
    };
    Some(buscados.iter().map(vivo).collect())
}

/// Lo que corre en los paneles, según el proceso principal de cada uno.
#[derive(Default)]
pub struct Examen {
    pub programas: HashMap<u32, Vec<String>>,
    pub nuevos: Vec<Lanzado>,
    /// Procesos ya mirados, para el examen siguiente.
    pub vistos: HashSet<u32>,
}

/// Un proceso que apareció en un panel.
pub struct Lanzado {
    /// Proceso principal del panel.
    pub raiz: u32,
    pub pid: u32,
    /// Como sale en la lista de procesos.
    pub nombre: String,
    /// Ejecutable; vacía si no se pudo leer.
    pub ruta: String,
    /// Con el programa en el primer lugar.
    pub argumentos: Vec<String>,
}

fn programa_y_descendientes(procesos: &[Proceso], pid: u32) -> Option<Vec<&Proceso>> {
    let propio = procesos.iter().find(|p| p.pid == pid)?;
    let mut vistos = vec![pid];
    let mut dentro = vec![propio];
    let mut n = 0;
    while n < vistos.len() {
        for p in procesos {
            // Un número de proceso se puede repetir: sin esto, dos podrían ser padres entre sí.
            if p.padre == vistos[n] && !vistos.contains(&p.pid) {
                vistos.push(p.pid);
                dentro.push(p);
            }
        }
        n += 1;
    }
    Some(dentro)
}

/// Hay otro Krust abierto aparte de este (no otra ventana suya, sino otro proceso).
pub fn hay_otro_krust() -> bool {
    let Some(nombre) = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.file_name()?.to_string_lossy().into_owned()))
    else {
        return false;
    };
    procesos_del_sistema()
        .iter()
        .any(|p| p.pid != std::process::id() && p.nombre.eq_ignore_ascii_case(&nombre))
}

/// Un proceso del sistema.
struct Proceso {
    pid: u32,
    padre: u32,
    nombre: String,
}

fn programas_entre(procesos: &[Proceso], pids: &[u32]) -> HashMap<u32, Vec<String>> {
    let hijos_de = |pid: u32| {
        procesos.iter().filter(move |p| {
            let auxiliar = matches!(
                p.nombre.to_lowercase().as_str(),
                "conhost.exe" | "openconsole.exe" | "conhost" | "ps" | "pgrep"
            );
            p.padre == pid && p.pid != pid && !auxiliar && !p.nombre.is_empty()
        })
    };
    let mut resultado: HashMap<u32, Vec<String>> = HashMap::new();
    for &pid in pids {
        let shell = procesos.iter().find(|p| p.pid == pid);
        let mut nombres = Vec::new();
        for hijo in hijos_de(pid) {
            // El `bin\bash.exe` de Git solo lanza el bash verdadero: cuenta lo que cuelga de este.
            let envoltorio = shell.is_some_and(|s| {
                matches!(s.nombre.to_lowercase().as_str(), "bash.exe" | "sh.exe")
                    && s.nombre.eq_ignore_ascii_case(&hijo.nombre)
            });
            if envoltorio {
                nombres.extend(hijos_de(hijo.pid).map(|p| p.nombre.clone()));
            } else {
                nombres.push(hijo.nombre.clone());
            }
        }
        if !nombres.is_empty() {
            resultado.insert(pid, nombres);
        }
    }
    resultado
}

/// Evita que un programa auxiliar abra una ventana de consola en Windows; en el resto no hace nada.
pub fn sin_ventana(orden: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        orden.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = orden;
}

#[cfg(windows)]
fn procesos_del_sistema() -> Vec<Proceso> {
    /// `PROCESSENTRY32W` de la API de Windows.
    #[repr(C)]
    struct Entrada {
        tamano: u32,
        _uso: u32,
        pid: u32,
        _monton: usize,
        _modulo: u32,
        _hilos: u32,
        padre: u32,
        _prioridad: i32,
        _opciones: u32,
        nombre: [u16; 260],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(opciones: u32, pid: u32) -> isize;
        fn Process32FirstW(foto: isize, entrada: *mut Entrada) -> i32;
        fn Process32NextW(foto: isize, entrada: *mut Entrada) -> i32;
        fn CloseHandle(objeto: isize) -> i32;
    }
    const SOLO_PROCESOS: u32 = 2;
    const INVALIDO: isize = -1;

    let mut entrada = Entrada {
        tamano: size_of::<Entrada>() as u32,
        _uso: 0,
        pid: 0,
        _monton: 0,
        _modulo: 0,
        _hilos: 0,
        padre: 0,
        _prioridad: 0,
        _opciones: 0,
        nombre: [0; 260],
    };
    let mut procesos = Vec::new();
    // SAFETY: `Entrada` tiene la disposición de `PROCESSENTRY32W` y lleva su tamaño, así que el
    // sistema no escribe fuera de ella; la foto se comprueba antes de usarla y se cierra una vez.
    unsafe {
        let foto = CreateToolhelp32Snapshot(SOLO_PROCESOS, 0);
        if foto == INVALIDO {
            return procesos;
        }
        let mut hay = Process32FirstW(foto, &mut entrada) != 0;
        while hay {
            let fin = entrada.nombre.iter().position(|&c| c == 0).unwrap_or(260);
            procesos.push(Proceso {
                pid: entrada.pid,
                padre: entrada.padre,
                nombre: String::from_utf16_lossy(&entrada.nombre[..fin]),
            });
            hay = Process32NextW(foto, &mut entrada) != 0;
        }
        CloseHandle(foto);
    }
    procesos
}

#[cfg(not(windows))]
fn procesos_del_sistema() -> Vec<Proceso> {
    let salida = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=", "-o", "ppid=", "-o", "comm="])
        .output();
    let Ok(salida) = salida else {
        return Vec::new();
    };
    String::from_utf8_lossy(&salida.stdout)
        .lines()
        .filter_map(|linea| {
            let (pid, resto) = linea.trim().split_once(' ')?;
            let (padre, nombre) = resto.trim().split_once(' ')?;
            Some(Proceso {
                pid: pid.parse().ok()?,
                padre: padre.parse().ok()?,
                nombre: nombre.trim().to_owned(),
            })
        })
        .collect()
}

/// Ejecutable y argumentos de un proceso; `None` si ya terminó o el sistema no deja verlo.
#[cfg(windows)]
pub fn detalle_de_proceso(pid: u32) -> Option<(String, Vec<String>)> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(permiso: u32, heredar: i32, pid: u32) -> isize;
        fn QueryFullProcessImageNameW(
            proceso: isize,
            formato: u32,
            ruta: *mut u16,
            letras: *mut u32,
        ) -> i32;
        fn CloseHandle(objeto: isize) -> i32;
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryInformationProcess(
            proceso: isize,
            clase: u32,
            datos: *mut u64,
            tamano: u32,
            usado: *mut u32,
        ) -> i32;
    }
    const CONSULTA_LIMITADA: u32 = 0x1000;
    const LINEA_DE_COMANDOS: u32 = 60;
    /// Donde empieza el texto: después de un `UNICODE_STRING`.
    const CABECERA: usize = 2 * size_of::<usize>();

    let mut ruta = vec![0u16; 32_768];
    let mut letras = ruta.len() as u32;
    // La línea más larga que admite Windows (64 KiB) y su cabecera.
    let mut datos = vec![0u64; 8_200];
    let tamano = size_of_val(datos.as_slice()) as u32;
    // SAFETY: los tamaños que se pasan son los de los vectores, así que el sistema no escribe fuera
    // de ellos; el proceso se comprueba antes de usarlo y se cierra una vez.
    let leida = unsafe {
        let proceso = OpenProcess(CONSULTA_LIMITADA, 0, pid);
        if proceso == 0 {
            return None;
        }
        if QueryFullProcessImageNameW(proceso, 0, ruta.as_mut_ptr(), &mut letras) == 0 {
            letras = 0;
        }
        let estado = NtQueryInformationProcess(
            proceso,
            LINEA_DE_COMANDOS,
            datos.as_mut_ptr(),
            tamano,
            &mut 0,
        );
        CloseHandle(proceso);
        estado >= 0
    };
    if !leida {
        return None;
    }
    let bytes: Vec<u8> = datos.iter().flat_map(|d| d.to_le_bytes()).collect();
    // Los primeros dos bytes de `UNICODE_STRING` son el largo del texto en bytes.
    let largo = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
    let linea: Vec<u16> = bytes
        .get(CABECERA..CABECERA + largo)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|par| u16::from_le_bytes(*par))
        .collect();
    Some((
        String::from_utf16_lossy(&ruta[..letras as usize]),
        partir_linea(&String::from_utf16_lossy(&linea)),
    ))
}

#[cfg(not(windows))]
pub fn detalle_de_proceso(pid: u32) -> Option<(String, Vec<String>)> {
    let ruta = std::fs::read_link(format!("/proc/{pid}/exe"))
        .map(|r| r.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let Ok(bytes) = std::fs::read(format!("/proc/{pid}/cmdline")) {
        let texto = String::from_utf8_lossy(&bytes);
        let argumentos = texto.trim_end_matches('\0').split('\0');
        return Some((ruta, argumentos.map(str::to_owned).collect()));
    }
    // macOS no tiene `/proc`.
    let salida = std::process::Command::new("ps")
        .args(["-o", "args=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let linea = String::from_utf8_lossy(&salida.stdout);
    Some((ruta, linea.split_whitespace().map(str::to_owned).collect()))
}

/// Separa los argumentos como los programas de Windows: las comillas agrupan y `\"` es una comilla.
#[cfg(any(windows, test))]
fn partir_linea(linea: &str) -> Vec<String> {
    let mut argumentos = Vec::new();
    let mut actual = String::new();
    // Un argumento vacío entre comillas también cuenta.
    let (mut empezado, mut entre_comillas) = (false, false);
    let mut letras = linea.chars().peekable();
    while let Some(c) = letras.next() {
        match c {
            '\\' => {
                let mut barras = 1;
                while letras.next_if_eq(&'\\').is_some() {
                    barras += 1;
                }
                let ante_comilla = letras.peek() == Some(&'"');
                let quedan = if ante_comilla { barras / 2 } else { barras };
                actual.extend(std::iter::repeat_n('\\', quedan));
                if ante_comilla && barras % 2 == 1 {
                    letras.next();
                    actual.push('"');
                }
            }
            '"' => entre_comillas = !entre_comillas,
            ' ' | '\t' if !entre_comillas => {
                if std::mem::take(&mut empezado) {
                    argumentos.push(std::mem::take(&mut actual));
                }
                continue;
            }
            c => actual.push(c),
        }
        empezado = true;
    }
    if empezado {
        argumentos.push(actual);
    }
    argumentos
}

/// Windows hereda de padres a hijos la orden de ignorar Ctrl+C. Si Krust se abrió desde un programa
/// que la tenía activa, nada de lo que corra en sus terminales podría detenerse con Ctrl+C.
#[cfg(windows)]
fn atender_ctrl_c() {
    // SAFETY: sin manejador, la función solo cambia un indicador de este proceso.
    unsafe {
        SetConsoleCtrlHandler(None, 0);
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetConsoleCtrlHandler(
        manejador: Option<unsafe extern "system" fn(u32) -> i32>,
        agregar: i32,
    ) -> i32;
}

impl SesionPty {
    /// Lanza el shell por defecto. `al_recibir` se llama desde el hilo lector
    /// cada vez que hay algo nuevo (sirve para pedir que se redibuje la ventana).
    /// `programa` vacío usa el shell por defecto del sistema; `directorio` vacío, la carpeta personal.
    pub fn iniciar(
        programa: &str,
        argumentos: &[String],
        directorio: &str,
        integracion: Integracion,
        columnas: u16,
        filas: u16,
        al_recibir: impl Fn(Prisa) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::iniciar_con(
            comando_shell(programa, argumentos, directorio, integracion),
            columnas,
            filas,
            al_recibir,
        )
    }

    pub fn iniciar_con(
        comando: CommandBuilder,
        columnas: u16,
        filas: u16,
        al_recibir: impl Fn(Prisa) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        #[cfg(windows)]
        atender_ctrl_c();
        let par = native_pty_system()
            .openpty(PtySize {
                rows: filas,
                cols: columnas,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("No se pudo crear el pseudoterminal: {e}"))?;

        let hijo = par
            .slave
            .spawn_command(comando)
            .map_err(|e| format!("No se pudo iniciar el shell: {e}"))?;
        // En Unix el extremo esclavo debe cerrarse aquí para detectar el fin del shell.
        drop(par.slave);

        let mut lector = par
            .master
            .try_clone_reader()
            .map_err(|e| format!("No se pudo leer del pseudoterminal: {e}"))?;
        let mut destino = par
            .master
            .take_writer()
            .map_err(|e| format!("No se pudo escribir en el pseudoterminal: {e}"))?;
        let (escritor, entradas) = mpsc::sync_channel::<Vec<u8>>(COLA_DE_ESCRITURA);
        thread::spawn(move || {
            while let Ok(bytes) = entradas.recv() {
                if destino.write_all(&bytes).is_err() {
                    break;
                }
                let _ = destino.flush();
            }
        });

        let al_recibir: Arc<dyn Fn(Prisa) + Send + Sync> = Arc::new(al_recibir);
        // Con la cola llena el lector espera, y con él el programa: así una salida continua no
        // llena la memoria.
        let (emisor, receptor) = mpsc::sync_channel(COLA);
        // Trozos leídos y trozos ya entregados, para saber si queda salida por entregar.
        let leidos = Arc::new(AtomicUsize::new(0));
        let entregados = Arc::new(AtomicUsize::new(0));
        let (leidos_lector, entregados_lector) = (Arc::clone(&leidos), Arc::clone(&entregados));

        let mut entrega = Entrega::nueva(emisor.clone(), Arc::clone(&al_recibir));
        thread::spawn(move || {
            let mut bufer = vec![0u8; 65_536];
            // En Windows la lectura no termina sola al salir el shell; el fin lo
            // informa el hilo que espera al proceso.
            while let Ok(n) = lector.read(&mut bufer) {
                if n == 0 {
                    break;
                }
                leidos_lector.fetch_add(1, Ordering::SeqCst);
                if !entrega.datos(&bufer[..n]) {
                    break;
                }
                entregados_lector.fetch_add(1, Ordering::SeqCst);
            }
        });

        let pid = hijo.process_id();
        let mut proceso = hijo;
        let matador = proceso.clone_killer();
        thread::spawn(move || {
            let codigo = proceso.wait().ok().map(|estado| estado.exit_code());
            // Margen para que el lector entregue la última salida antes del aviso. El tope evita
            // esperar para siempre si el panel ya no existe.
            for _ in 0..200 {
                let antes = leidos.load(Ordering::SeqCst);
                thread::sleep(Duration::from_millis(150));
                if leidos.load(Ordering::SeqCst) == antes
                    && entregados.load(Ordering::SeqCst) == antes
                {
                    break;
                }
            }
            Entrega::nueva(emisor, al_recibir).terminar(codigo);
        });

        Ok(Self {
            extremo: Extremo::Proceso {
                maestro: par.master,
                matador,
            },
            escritor,
            receptor,
            pid,
        })
    }

    /// Identificador del proceso del shell; las conexiones no tienen.
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// El `ssh` escrito a mano que ocupa la terminal, con su programa y argumentos.
    pub fn ssh_a_mano(&self) -> Option<(String, Vec<String>)> {
        let (_pid, programa, argumentos) = ssh_de(self.pid?)?;
        // Con `&` queda detrás, y lo que se escriba va al shell de este equipo.
        #[cfg(unix)]
        if let Extremo::Proceso { maestro, .. } = &self.extremo
            && maestro.process_group_leader() != i32::try_from(_pid).ok()
        {
            return None;
        }
        Some((programa, argumentos))
    }

    /// Envía bytes al shell (teclas, texto pegado).
    pub fn escribir(&mut self, bytes: &[u8]) {
        let bytes = match &self.extremo {
            Extremo::Telnet(enlace) => enlace.enviar(bytes),
            Extremo::Proceso { .. } | Extremo::Serie => bytes.to_vec(),
        };
        self.encolar(bytes);
    }

    /// Con la cola llena, el otro lado dejó de leer: lo que no cabe se pierde en vez de acumularse
    /// sin fin o de detener la ventana.
    fn encolar(&self, bytes: Vec<u8>) {
        let _ = self.escritor.try_send(bytes);
    }

    /// Avisa al shell del nuevo tamaño de la ventana.
    pub fn redimensionar(&self, columnas: u16, filas: u16) {
        match &self.extremo {
            Extremo::Proceso { maestro, .. } => {
                let _ = maestro.resize(PtySize {
                    rows: filas,
                    cols: columnas,
                    pixel_width: 0,
                    pixel_height: 0,
                });
            }
            Extremo::Telnet(enlace) => {
                self.encolar(enlace.redimensionar(columnas, filas));
            }
            Extremo::Serie => {}
        }
    }
}

impl Drop for SesionPty {
    fn drop(&mut self) {
        match &mut self.extremo {
            Extremo::Proceso { matador, .. } => {
                let _ = matador.kill();
            }
            Extremo::Telnet(enlace) => enlace.cerrar(),
            Extremo::Serie => {}
        }
    }
}

/// Busca un ejecutable en las carpetas de la variable PATH.
pub fn buscar_en_path(nombre: &str) -> Option<PathBuf> {
    let rutas = std::env::var_os("PATH")?;
    std::env::split_paths(&rutas)
        .map(|carpeta| carpeta.join(nombre))
        .find(|ruta| ruta.is_file())
}

/// Shell por defecto: en Windows PowerShell 7 si existe, si no PowerShell clásico o `cmd`;
/// en el resto de sistemas, el que indique `SHELL`.
fn comando_shell(
    elegido: &str,
    argumentos: &[String],
    directorio: &str,
    integracion: Integracion,
) -> CommandBuilder {
    let programa: PathBuf = if !elegido.trim().is_empty() {
        PathBuf::from(elegido.trim())
    } else if cfg!(windows) {
        buscar_en_path("pwsh.exe")
            .or_else(|| buscar_en_path("powershell.exe"))
            .unwrap_or_else(|| PathBuf::from("cmd.exe"))
    } else {
        std::env::var_os("SHELL")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/bin/sh"))
    };

    let nombre = programa
        .file_stem()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut comando = CommandBuilder::new(&programa);
    if argumentos.is_empty() {
        integrar_shell(&mut comando, &nombre, integracion);
    } else {
        // Con argumentos propios no se inyecta nada: el usuario manda.
        comando.args(argumentos);
    }
    if std::env::var_os("CLAUDECODE").is_some() {
        for (nombre, _) in std::env::vars_os() {
            if es_de_un_agente(&nombre.to_string_lossy()) {
                comando.env_remove(nombre);
            }
        }
    }
    comando.env("TERM", "xterm-256color");
    comando.env("COLORTERM", "truecolor");
    comando.env("TERM_PROGRAM", "krust");
    comando.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
    if integracion.avisa_de_agentes {
        comando.env("KRUST_AVISA", "1");
    } else {
        comando.env_remove("KRUST_AVISA");
    }
    if integracion.prompt_propio
        && let Some(ruta) = crate::configuracion::prompt::Prompt::ruta().filter(|r| r.is_file())
    {
        comando.env("STARSHIP_CONFIG", ruta);
    }
    let propio = std::path::Path::new(directorio.trim());
    if !directorio.trim().is_empty() && propio.is_dir() {
        comando.cwd(propio);
    } else if let Some(inicio) = std::env::home_dir() {
        comando.cwd(inicio);
    }
    comando
}

/// Variables que Claude Code pone en los programas que lanza. Si Krust se abrió desde uno de ellos,
/// sus terminales no deben heredarlas: quitan los colores y hacen creer que siguen dentro de él.
fn es_de_un_agente(variable: &str) -> bool {
    matches!(
        variable,
        "CLAUDECODE"
            | "CLAUDE_PID"
            | "CLAUDE_EFFORT"
            | "CLAUDE_CODE_ENTRYPOINT"
            | "CLAUDE_CODE_EXECPATH"
            | "NO_COLOR"
            | "GIT_EDITOR"
            | "GIT_ASKPASS"
            | "GIT_TERMINAL_PROMPT"
    ) || ["SESSION", "CHILD", "MESSAGING", "STARTER"]
        .iter()
        .any(|p| {
            variable
                .strip_prefix("CLAUDE_CODE_")
                .is_some_and(|resto| resto.starts_with(p))
        })
}

/// Qué se le agrega al shell al abrirlo, sin modificar ningún archivo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Integracion {
    /// Anuncia la carpeta actual y dónde empieza y termina cada comando.
    pub avisar: bool,
    /// Usa el prompt de Starship en PowerShell, lo active o no el perfil del usuario.
    pub starship: bool,
    /// Starship usa el prompt elegido en Ajustes y no el del usuario.
    pub prompt_propio: bool,
    /// Krust notifica lo que hacen los agentes: sus propios avisos (hooks) pueden callar.
    pub avisa_de_agentes: bool,
}

/// Script de PowerShell que activa Starship si está instalado y el perfil no lo hizo ya.
const SCRIPT_CON_STARSHIP: &str = "\
if ($function:prompt.Module.Name -ne 'starship') { \
$s = Get-Command starship -CommandType Application -ErrorAction Ignore | Select-Object -First 1; \
if ($s) { Invoke-Expression (& $s init powershell) } }; ";

/// Script de PowerShell que devuelve el prompt normal si el perfil activó Starship. Va antes de
/// `SCRIPT_POWERSHELL`, que envuelve el prompt que encuentre.
const SCRIPT_SIN_STARSHIP: &str = "\
if ($function:prompt.Module.Name -eq 'starship') { \
function global:prompt { \
'PS ' + $executionContext.SessionState.Path.CurrentLocation + ('>' * ($nestedPromptLevel + 1)) + ' ' }; \
Remove-Item Env:VIRTUAL_ENV_DISABLE_PROMPT -ErrorAction Ignore; \
if (Get-Module PSReadLine) { \
Set-PSReadLineOption -ContinuationPrompt '>> ' -ExtraPromptLineCount 0 } }; ";

/// Script de PowerShell que envuelve el `prompt` del usuario para anunciar la carpeta
/// actual (OSC 9;9) y las marcas de prompt (OSC 133) antes de cada línea de comandos, y la lectura
/// de la línea para anunciar cuándo empieza a ejecutarse. No modifica ningún archivo.
///
/// Al abrir y después de `clear` no hay nada que separar: en la primera fila, al prompt se le quita
/// la línea en blanco inicial, y se le descuenta a PSReadLine, que cuenta las que ocupa. En el
/// siguiente se le devuelve, por si el prompt del usuario solo la fijó al empezar.
// El `Write-Error` silencioso devuelve a `$?` su valor, que el prompt del usuario puede mostrar.
const SCRIPT_POWERSHELL: &str = "\
$global:__krust_prompt = $function:prompt; \
function global:prompt { \
$ok = $?; \
if (-not $ok) { Write-Error '' -ErrorAction Ignore }; \
if ($null -ne $global:__krust_lineas) { \
Set-PSReadLineOption -ExtraPromptLineCount $global:__krust_lineas; \
$global:__krust_lineas = $null; \
if (-not $ok) { Write-Error '' -ErrorAction Ignore } }; \
$r = & $global:__krust_prompt; \
$arriba = -not $global:__krust_visto; \
$global:__krust_visto = $true; \
if (-not $arriba) { try { $arriba = [Console]::CursorTop -eq 0 } catch { } }; \
if ($arriba) { \
$s = ([string]$r).TrimStart([char]13, [char]10); \
if ($s.Length -lt ([string]$r).Length -and (Get-Module PSReadLine)) { \
$n = (Get-PSReadLineOption).ExtraPromptLineCount; \
if ($n -gt 0) { $global:__krust_lineas = $n; Set-PSReadLineOption -ExtraPromptLineCount ($n - 1) } }; \
$r = $s }; \
$l = $executionContext.SessionState.Path.CurrentLocation; \
$e = [char]27; $q = [char]34; $st = $e + '\\'; \
$m = $e + ']133;D;' + $(if ($ok) { 0 } else { 1 }) + $st + $e + ']133;A' + $st; \
if ($l.Provider.Name -eq 'FileSystem') { \
$m += $e + ']9;9;' + $q + $l.ProviderPath + $q + $st \
}; \
return ($m + $r + $e + ']133;B' + $st) }; \
if ($function:PSConsoleHostReadLine) { \
$global:__krust_leer = $function:PSConsoleHostReadLine; \
function global:PSConsoleHostReadLine { \
$linea = & $global:__krust_leer; \
[Console]::Write([char]27 + ']133;C' + [char]27 + '\\'); \
return $linea } }";

/// PowerShell 7 lista las carpetas sobre un bloque azul: quedan en azul y sin fondo. Si el usuario
/// eligió otro color, se respeta.
const SCRIPT_CARPETAS: &str = "\
if ((Test-Path Variable:PSStyle) -and $PSStyle.FileInfo.Directory -eq ([char]27 + '[44;1m')) { \
$PSStyle.FileInfo.Directory = [char]27 + '[34;1m' }; ";

/// Activa el aviso de carpeta actual en los shells que lo permiten sin tocar archivos del usuario.
fn integrar_shell(comando: &mut CommandBuilder, nombre: &str, integracion: Integracion) {
    match nombre {
        "pwsh" | "powershell" => {
            let mut guion = String::from(if integracion.starship {
                SCRIPT_CON_STARSHIP
            } else {
                SCRIPT_SIN_STARSHIP
            });
            if integracion.avisar {
                guion.push_str(SCRIPT_CARPETAS);
                guion.push_str(SCRIPT_POWERSHELL);
            }
            comando.args(["-NoLogo", "-NoExit", "-Command", &guion]);
        }
        // `PROMPT` admite secuencias de escape; solo se define si el usuario no tiene la suya.
        "cmd" if integracion.avisar && std::env::var_os("PROMPT").is_none() => {
            comando.env("PROMPT", "$E]133;A$E\\$E]9;9;$P$E\\$P$G$E]133;B$E\\");
        }
        _ => {}
    }
}

#[cfg(test)]
mod pruebas {
    #[cfg(windows)]
    const TODO: Integracion = Integracion {
        avisar: true,
        starship: true,
        prompt_propio: false,
        avisa_de_agentes: true,
    };

    #[test]
    fn solo_se_quitan_las_variables_de_la_sesion_del_agente() {
        assert!(es_de_un_agente("NO_COLOR"));
        assert!(es_de_un_agente("CLAUDE_CODE_SESSION_ID"));
        // Configuración del usuario.
        assert!(!es_de_un_agente("CLAUDE_CODE_USE_BEDROCK"));
        assert!(!es_de_un_agente("PATH"));
    }

    #[test]
    fn el_envoltorio_de_git_bash_no_cuenta_como_programa() {
        let p = |pid, padre, nombre: &str| Proceso {
            pid,
            padre,
            nombre: nombre.to_owned(),
        };
        let mut procesos = vec![
            p(10, 1, "bash.exe"),
            p(11, 10, "bash.exe"),
            p(12, 10, "conhost.exe"),
        ];
        assert!(programas_entre(&procesos, &[10]).is_empty());
        procesos.push(p(13, 11, "vim.exe"));
        assert_eq!(programas_entre(&procesos, &[10])[&10], ["vim.exe"]);
    }

    #[test]
    fn separa_los_argumentos_como_windows() {
        let casos: [(&str, &[&str]); 4] = [
            (
                r#""C:\Mis cosas\a.exe" -x  "b c""#,
                &["C:\\Mis cosas\\a.exe", "-x", "b c"],
            ),
            (
                r#"bash -c "echo \"a b\"" "" fin"#,
                &["bash", "-c", "echo \"a b\"", "", "fin"],
            ),
            (r#"rd "C:\\" /s"#, &["rd", "C:\\", "/s"]),
            ("  ", &[]),
        ];
        for (linea, esperado) in casos {
            assert_eq!(super::partir_linea(linea), esperado, "{linea}");
        }
    }

    #[test]
    fn trae_una_sola_vez_lo_que_se_lanza_en_un_panel() {
        #[cfg(windows)]
        let mut padre = std::process::Command::new("cmd")
            .args(["/c", "ping -n 8 127.0.0.1 > nul"])
            .spawn()
            .unwrap();
        #[cfg(not(windows))]
        let mut padre = std::process::Command::new("sh")
            .args(["-c", "sleep 8; true"])
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(800));
        let pids = [padre.id()];
        let primero = super::examinar(&pids, Some(HashSet::new()));
        let segundo = super::examinar(&pids, Some(primero.vistos.clone()));
        let _ = padre.kill();
        let _ = padre.wait();
        let lanzado = primero
            .nuevos
            .iter()
            .find(|l| l.argumentos.iter().any(|a| a == "8"))
            .expect("debe traer el programa con sus argumentos");
        assert_eq!(lanzado.raiz, pids[0]);
        assert!(!lanzado.ruta.is_empty());
        assert!(segundo.nuevos.is_empty() && !segundo.programas.is_empty());
    }

    #[test]
    fn detecta_los_programas_que_cuelgan_de_un_proceso() {
        #[cfg(windows)]
        let mut padre = std::process::Command::new("cmd")
            .args(["/c", "ping -n 6 127.0.0.1 > nul"])
            .spawn()
            .unwrap();
        #[cfg(not(windows))]
        let mut padre = std::process::Command::new("sh")
            .args(["-c", "sleep 4; true"])
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(800));
        let hijos = super::programas_hijos(&[padre.id()]);
        let _ = padre.kill();
        let _ = padre.wait();
        let nombres = hijos.get(&padre.id()).cloned().unwrap_or_default();
        assert!(
            nombres
                .iter()
                .any(|n| n.to_lowercase().starts_with("ping") || n == "sleep"),
            "hijos encontrados: {nombres:?}"
        );
    }

    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn lee_la_salida_de_un_comando_y_avisa_del_final() {
        let comando = if cfg!(windows) {
            let mut c = CommandBuilder::new("cmd.exe");
            c.args(["/c", "echo krust_prueba"]);
            c
        } else {
            let mut c = CommandBuilder::new("sh");
            c.args(["-c", "echo krust_prueba"]);
            c
        };
        let mut sesion = SesionPty::iniciar_con(comando, 80, 24, |_| {}).expect("debe iniciar");

        let limite = Instant::now() + Duration::from_secs(10);
        let mut salida = Vec::new();
        let mut terminado = false;
        let mut respondido = false;
        while Instant::now() < limite && !terminado {
            match sesion.receptor.recv_timeout(Duration::from_millis(200)) {
                Ok(EventoPty::Datos(bytes)) => {
                    salida.extend(bytes);
                    // ConPTY consulta la posición del cursor y espera respuesta.
                    let consulta = b"\x1b[6n";
                    if !respondido && salida.windows(consulta.len()).any(|v| v == consulta) {
                        sesion.escribir(b"\x1b[1;1R");
                        respondido = true;
                    }
                }
                Ok(EventoPty::Terminado(_)) => terminado = true,
                Err(_) => {}
            }
        }

        assert!(
            String::from_utf8_lossy(&salida).contains("krust_prueba"),
            "salida recibida: {:?}",
            String::from_utf8_lossy(&salida)
        );
        assert!(terminado, "no se informó el fin del proceso");
    }

    /// Aunque Krust herede la orden de ignorar Ctrl+C, los programas de sus terminales la atienden.
    #[test]
    #[cfg(windows)]
    fn ctrl_c_detiene_un_programa_aunque_krust_lo_ignore() {
        // SAFETY: igual que en `atender_ctrl_c`.
        unsafe {
            SetConsoleCtrlHandler(None, 1);
        }
        let mut comando = CommandBuilder::new("ping.exe");
        comando.args(["-t", "127.0.0.1"]);
        let mut sesion = SesionPty::iniciar_con(comando, 80, 24, |_| {}).expect("debe iniciar");
        let limite = Instant::now() + Duration::from_secs(10);
        let mut enviado = false;
        let mut salida = Vec::new();
        while Instant::now() < limite {
            match sesion.receptor.recv_timeout(Duration::from_millis(200)) {
                Ok(EventoPty::Datos(bytes)) => {
                    if bytes.windows(4).any(|v| v == b"\x1b[6n") {
                        sesion.escribir(b"\x1b[1;1R");
                    }
                    salida.extend(bytes);
                    if !enviado && salida.windows(4).any(|v| v == b"TTL=") {
                        sesion.escribir(&[0x03]);
                        enviado = true;
                    }
                }
                Ok(EventoPty::Terminado(_)) => {
                    assert!(enviado, "ping terminó solo");
                    return;
                }
                Err(_) => {}
            }
        }
        panic!("ping siguió en marcha después de Ctrl+C (enviado: {enviado})");
    }

    /// Comprueba de punta a punta que el shell anuncia su carpeta (OSC 9;9) al mostrar el prompt.
    #[cfg(windows)]
    fn anuncia_la_carpeta(shell: &str, nombre: &str) {
        if buscar_en_path(nombre).is_none() {
            return;
        }
        let mut sesion =
            SesionPty::iniciar(shell, &[], "", TODO, 100, 30, |_| {}).expect("debe iniciar");
        let limite = Instant::now() + Duration::from_secs(20);
        let mut salida = Vec::new();
        let mut respondido = false;
        while Instant::now() < limite {
            if let Ok(EventoPty::Datos(bytes)) =
                sesion.receptor.recv_timeout(Duration::from_millis(200))
            {
                salida.extend(bytes);
                let consulta = b"\x1b[6n";
                if !respondido && salida.windows(consulta.len()).any(|v| v == consulta) {
                    sesion.escribir(b"\x1b[1;1R");
                    respondido = true;
                }
                let contiene = |aguja: &[u8]| salida.windows(aguja.len()).any(|v| v == aguja);
                if contiene(b"\x1b]9;9;") && contiene(b"\x1b]133;A") {
                    return;
                }
            }
        }
        panic!(
            "sin aviso de carpeta; salida: {:?}",
            String::from_utf8_lossy(&salida)
        );
    }

    #[test]
    #[cfg(windows)]
    fn powershell_anuncia_la_carpeta_actual() {
        anuncia_la_carpeta("", "pwsh.exe");
    }

    #[test]
    #[cfg(windows)]
    fn cmd_anuncia_la_carpeta_actual() {
        // Solo si el usuario no definió su propio PROMPT.
        if std::env::var_os("PROMPT").is_none() {
            anuncia_la_carpeta("cmd.exe", "cmd.exe");
        }
    }
}
