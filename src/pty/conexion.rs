//! Terminales que no son un programa de este equipo: servidores telnet y puertos serie.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::acceso::{Acceso, Contestacion, Pide, UltimaLinea};
use super::telnet::{self, Telnet};
use super::{COLA, COLA_DE_ESCRITURA, Entrega, Extremo, Prisa, SesionPty};

const ESPERA_DE_CONEXION: Duration = Duration::from_secs(10);

/// Lo que se espera por datos del puerto serie antes de mirar si hay algo que escribir. Windows no
/// deja leer y escribir a la vez en un puerto abierto así.
const TURNO_DE_LECTURA: Duration = Duration::from_millis(15);

/// Lo que comparten la ventana y el hilo que lee del servidor.
pub struct EnlaceTelnet {
    protocolo: Mutex<Telnet>,
    /// Vacío hasta que se conecta.
    socket: Mutex<Option<TcpStream>>,
    cerrado: AtomicBool,
    acceso: Mutex<Acceso>,
    /// Para mostrar lo que se escribe cuando el servidor no hace eco.
    eco: Mutex<Entrega>,
}

fn tomar<T>(candado: &Mutex<T>) -> MutexGuard<'_, T> {
    candado.lock().unwrap_or_else(PoisonError::into_inner)
}

impl EnlaceTelnet {
    /// Convierte lo escrito en lo que espera el servidor.
    pub fn enviar(&self, bytes: &[u8]) -> Vec<u8> {
        if !telnet::es_respuesta(bytes) {
            tomar(&self.acceso).olvidar();
        }
        let resultado = tomar(&self.protocolo).enviar(bytes);
        if !resultado.texto.is_empty() {
            // Con la cola llena no se espera: esto corre en el hilo de la ventana, que la vacía.
            tomar(&self.eco).intentar(resultado.texto);
        }
        resultado.red
    }

    pub fn redimensionar(&self, columnas: u16, filas: u16) -> Vec<u8> {
        tomar(&self.protocolo).redimensionar(columnas, filas)
    }

    pub fn cerrar(&self) {
        self.cerrado.store(true, Ordering::SeqCst);
        if let Some(socket) = tomar(&self.socket).take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    /// Escribe en el servidor sin mezclar lo que envían la ventana y el hilo que lee.
    fn escribir(&self, socket: &Mutex<TcpStream>, bytes: &[u8]) -> bool {
        bytes.is_empty() || tomar(socket).write_all(bytes).is_ok()
    }
}

fn conectar(servidor: &str, puerto: u16) -> std::io::Result<TcpStream> {
    let mut ultimo = None;
    for direccion in (servidor, puerto).to_socket_addrs()? {
        match TcpStream::connect_timeout(&direccion, ESPERA_DE_CONEXION) {
            Ok(socket) => {
                socket.set_nodelay(true)?;
                return Ok(socket);
            }
            Err(error) => ultimo = Some(error),
        }
    }
    Err(ultimo.unwrap_or_else(|| ErrorKind::NotFound.into()))
}

impl SesionPty {
    /// Se conecta en segundo plano; si falla, el motivo se ve en la terminal.
    pub fn telnet(
        servidor: &str,
        puerto: u16,
        acceso: Acceso,
        columnas: u16,
        filas: u16,
        al_recibir: impl Fn(Prisa) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let servidor = servidor.trim().to_owned();
        if servidor.is_empty() {
            return Err("Falta el servidor en el perfil telnet.".to_owned());
        }
        let (emisor, receptor) = mpsc::sync_channel(COLA);
        let (escritor, entradas) = mpsc::sync_channel::<Vec<u8>>(COLA_DE_ESCRITURA);
        let mut entrega = Entrega::nueva(emisor, Arc::new(al_recibir));
        let enlace = Arc::new(EnlaceTelnet {
            protocolo: Mutex::new(Telnet::nuevo(columnas, filas)),
            socket: Mutex::new(None),
            cerrado: AtomicBool::new(false),
            acceso: Mutex::new(acceso),
            eco: Mutex::new(entrega.clone()),
        });
        let suyo = Arc::clone(&enlace);
        thread::spawn(move || {
            let presentacion = format!(
                "\x1b[33mTelnet no cifra: lo que escribas, contraseñas incluidas, viaja a la vista.\x1b[0m\r\n\
                 Conectando con {servidor}:{puerto}…\r\n"
            );
            entrega.datos(presentacion.as_bytes());
            if let Err(error) = atender_telnet(&suyo, &servidor, puerto, entradas, &mut entrega) {
                entrega.datos(format!("No se pudo conectar: {error}\r\n").as_bytes());
            }
            entrega.terminar(None);
        });
        Ok(Self {
            extremo: Extremo::Telnet(enlace),
            escritor,
            receptor,
            pid: None,
        })
    }

    /// Abre un puerto serie con 8 bits de datos, sin paridad y con un bit de parada.
    pub fn serie(
        puerto: &str,
        velocidad: u32,
        al_recibir: impl Fn(Prisa) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let puerto = puerto.trim().to_owned();
        if puerto.is_empty() {
            return Err("Falta el puerto en el perfil serie.".to_owned());
        }
        let (emisor, receptor) = mpsc::sync_channel(COLA);
        let (escritor, entradas) = mpsc::sync_channel::<Vec<u8>>(COLA_DE_ESCRITURA);
        let mut entrega = Entrega::nueva(emisor, Arc::new(al_recibir));
        // Al soltar la sesión se cierra `escritor`, y con eso termina el hilo.
        thread::spawn(move || {
            let abierto = serialport::new(puerto.as_str(), velocidad)
                .timeout(TURNO_DE_LECTURA)
                .dtr_on_open(true)
                .open();
            match abierto {
                Ok(mut abierto) => {
                    let aviso = format!("Abierto {puerto} a {velocidad} baudios.\r\n");
                    entrega.datos(aviso.as_bytes());
                    atender_serie(&mut *abierto, &entradas, &mut entrega);
                }
                Err(error) => {
                    let texto = format!("No se pudo abrir {puerto}: {error}\r\n");
                    entrega.datos(texto.as_bytes());
                }
            }
            entrega.terminar(None);
        });
        Ok(Self {
            extremo: Extremo::Serie,
            escritor,
            receptor,
            pid: None,
        })
    }
}

/// Lee del servidor hasta que se corte. El error es solo de la conexión inicial.
fn atender_telnet(
    enlace: &Arc<EnlaceTelnet>,
    servidor: &str,
    puerto: u16,
    entradas: Receiver<Vec<u8>>,
    entrega: &mut Entrega,
) -> std::io::Result<()> {
    let mut lector = conectar(servidor, puerto)?;
    let escritura = Arc::new(Mutex::new(lector.try_clone()?));
    *tomar(&enlace.socket) = Some(lector.try_clone()?);
    // El panel pudo cerrarse mientras se conectaba.
    if enlace.cerrado.load(Ordering::SeqCst) {
        enlace.cerrar();
        return Ok(());
    }
    let (suyo, destino) = (Arc::clone(enlace), Arc::clone(&escritura));
    thread::spawn(move || {
        while let Ok(bytes) = entradas.recv() {
            if !suyo.escribir(&destino, &bytes) {
                break;
            }
        }
    });
    let mut bufer = vec![0u8; 65_536];
    loop {
        let n = match lector.read(&mut bufer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let recibido = tomar(&enlace.protocolo).recibir(&bufer[..n]);
        if !enlace.escribir(&escritura, &recibido.red)
            || (!recibido.texto.is_empty() && !entrega.datos(&recibido.texto))
        {
            break;
        }
        let contestacion = tomar(&enlace.acceso).contestar(&recibido.texto);
        if let Some(contestacion) = contestacion {
            let envio = preparar(&mut tomar(&enlace.protocolo), contestacion);
            if !enlace.escribir(&escritura, &envio.red)
                || (!envio.texto.is_empty() && !entrega.datos(&envio.texto))
            {
                break;
            }
        }
    }
    let _ = lector.shutdown(Shutdown::Both);
    Ok(())
}

/// El usuario se ve como si se escribiera; la contraseña, nunca.
fn preparar(protocolo: &mut Telnet, contestacion: Contestacion) -> telnet::Resultado {
    match contestacion {
        Contestacion::Usuario(usuario) => protocolo.enviar(format!("{usuario}\r").as_bytes()),
        Contestacion::Clave(clave) => telnet::Resultado {
            texto: Vec::new(),
            red: telnet::linea_directa(&clave),
        },
    }
}

/// Se conecta y mira qué pide el servidor. Con `acceso`, también si lo acepta. Devuelve si se entra
/// (`None` si no se llegó a saber) y cómo decirlo.
pub fn probar_telnet(servidor: &str, puerto: u16, mut acceso: Acceso) -> (Option<bool>, String) {
    /// Silencio con el que se da por terminado lo que el servidor tenía que decir. Tras la
    /// contraseña se espera más: muchos demoran a propósito el rechazo.
    const SILENCIO: Duration = Duration::from_millis(1_500);
    const SILENCIO_TRAS_LA_CLAVE: Duration = Duration::from_secs(4);
    const TODO: Duration = Duration::from_secs(20);

    let mut socket = match conectar(servidor.trim(), puerto) {
        Ok(socket) => socket,
        Err(error) => return (None, format!("No se pudo conectar: {error}")),
    };
    let _ = socket.set_read_timeout(Some(Duration::from_millis(200)));
    let mut protocolo = Telnet::nuevo(80, 24);
    let mut linea = UltimaLinea::default();
    let mut bufer = [0; 4_096];
    let (mut dijo_algo, mut con_clave, mut cortado) = (false, false, false);
    let mut tras_la_clave = Vec::new();
    let empezo = Instant::now();
    let mut ultimo = Instant::now();
    while empezo.elapsed() < TODO {
        let silencio = match (dijo_algo, con_clave) {
            (false, _) => TODO / 2,
            (true, false) => SILENCIO,
            (true, true) => SILENCIO_TRAS_LA_CLAVE,
        };
        if ultimo.elapsed() > silencio {
            break;
        }
        let n = match socket.read(&mut bufer) {
            Ok(0) => {
                cortado = true;
                break;
            }
            Ok(n) => n,
            Err(e) if es_pasajero(&e) => continue,
            Err(_) => {
                cortado = true;
                break;
            }
        };
        ultimo = Instant::now();
        let recibido = protocolo.recibir(&bufer[..n]);
        dijo_algo |= !recibido.texto.is_empty();
        linea.agregar(&recibido.texto);
        if con_clave && tras_la_clave.len() < bufer.len() {
            tras_la_clave.extend(&recibido.texto);
        }
        let mut red = recibido.red;
        if let Some(contestacion) = acceso.contestar(&recibido.texto) {
            con_clave |= matches!(contestacion, Contestacion::Clave(_));
            red.extend(preparar(&mut protocolo, contestacion).red);
        }
        if !red.is_empty() && socket.write_all(&red).is_err() {
            cortado = true;
            break;
        }
    }
    let _ = socket.shutdown(Shutdown::Both);

    let pide = linea.pide();
    if con_clave {
        let dicho = String::from_utf8_lossy(&tras_la_clave).to_lowercase();
        let rechazo = ["incorrect", "denied", "fail", "invalid", "bad password"];
        return if pide.is_some() || rechazo.iter().any(|r| dicho.contains(r)) {
            (Some(false), "No aceptó ese usuario o contraseña.".into())
        } else if cortado || linea.texto().is_empty() {
            (
                None,
                "Recibió la contraseña, pero no se sabe si la aceptó.".into(),
            )
        } else {
            (Some(true), "Entra con ese usuario y contraseña.".into())
        };
    }
    match pide {
        Some(Pide::Usuario) => (Some(false), "Pide usuario.".into()),
        Some(Pide::Clave) => (Some(false), "Pide contraseña.".into()),
        None if cortado => (None, "Se conectó, pero el servidor cortó.".into()),
        None if !dijo_algo => (None, "Se conectó, pero el servidor no dijo nada.".into()),
        None => (Some(true), "Entra sin pedir usuario ni contraseña.".into()),
    }
}

/// Alterna entre escribir lo pendiente y leer, hasta que el puerto falle o se cierre el panel.
fn atender_serie(
    puerto: &mut dyn serialport::SerialPort,
    entradas: &Receiver<Vec<u8>>,
    entrega: &mut Entrega,
) {
    /// Lo que se escribe de una vez, para no dejar de leer mientras se pega un texto largo.
    const TROZO: usize = 256;
    const MAXIMO_PENDIENTE: usize = 1 << 20;
    let mut pendiente: Vec<u8> = Vec::new();
    let mut bufer = vec![0u8; 4_096];
    loop {
        loop {
            match entradas.try_recv() {
                // Un equipo que no recibe no puede hacer que esto crezca sin fin.
                Ok(_) if pendiente.len() > MAXIMO_PENDIENTE => {}
                Ok(bytes) => pendiente.extend(bytes),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if !pendiente.is_empty() {
            let trozo = pendiente.len().min(TROZO);
            match puerto.write(&pendiente[..trozo]) {
                Ok(n) => drop(pendiente.drain(..n)),
                Err(e) if es_pasajero(&e) => {}
                Err(_) => return,
            }
        }
        match puerto.read(&mut bufer) {
            Ok(n) if n > 0 => {
                if !entrega.datos(&bufer[..n]) {
                    return;
                }
            }
            Ok(_) => {}
            Err(e) if es_pasajero(&e) => {}
            Err(_) => return,
        }
    }
}

fn es_pasajero(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::TimedOut | ErrorKind::Interrupted | ErrorKind::WouldBlock
    )
}

/// Nombres de los puertos serie de este equipo.
pub fn puertos_serie() -> Vec<String> {
    let mut puertos: Vec<String> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.port_name)
        .collect();
    puertos.sort();
    puertos
}

#[cfg(test)]
mod pruebas {
    use super::super::EventoPty;
    use super::*;
    use std::net::TcpListener;

    fn leer_hasta(sesion: &SesionPty, buscado: &str) -> String {
        let mut texto = String::new();
        while !texto.contains(buscado) {
            match sesion.receptor.recv_timeout(Duration::from_secs(5)) {
                Ok(EventoPty::Datos(b)) => texto.push_str(&String::from_utf8_lossy(&b)),
                Ok(EventoPty::Terminado(_)) => texto.push_str("[fin]"),
                Err(_) => panic!("no llegó «{buscado}»: {texto:?}"),
            }
        }
        texto
    }

    #[test]
    fn telnet_conversa_con_un_servidor_y_avisa_del_corte() {
        let servidor = TcpListener::bind("127.0.0.1:0").unwrap();
        let puerto = servidor.local_addr().unwrap().port();
        let hilo = thread::spawn(move || {
            let (mut cliente, _) = servidor.accept().unwrap();
            cliente
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            // Pide el tamaño y se encarga del eco.
            cliente
                .write_all(b"\xff\xfd\x1f\xff\xfb\x01clave: ")
                .unwrap();
            let mut recibido = Vec::new();
            let mut bufer = [0; 256];
            while !recibido.ends_with(b"hola\r\n") {
                let n = cliente.read(&mut bufer).unwrap();
                recibido.extend(&bufer[..n]);
            }
            recibido
        });
        let mut sesion =
            SesionPty::telnet("127.0.0.1", puerto, Acceso::nuevo("", None), 90, 30, |_| {})
                .unwrap();
        let inicio = leer_hasta(&sesion, "clave: ");
        assert!(inicio.contains("no cifra"));
        sesion.escribir(b"hola\r");
        assert!(leer_hasta(&sesion, "[fin]").ends_with("[fin]"));
        let recibido = hilo.join().unwrap();
        let tamano = [255, 250, 31, 0, 90, 0, 30, 255, 240];
        assert!(recibido.windows(tamano.len()).any(|v| v == tamano));
    }

    /// Un servidor que pide usuario y contraseña, y no hace eco. Atiende dos conexiones.
    fn servidor_con_clave() -> u16 {
        let servidor = TcpListener::bind("127.0.0.1:0").unwrap();
        let puerto = servidor.local_addr().unwrap().port();
        thread::spawn(move || {
            for cliente in servidor.incoming().take(2) {
                let mut cliente = cliente.unwrap();
                let espera = Some(Duration::from_secs(5));
                cliente.set_read_timeout(espera).unwrap();
                let mut leer = |pregunta: &str| {
                    let _ = cliente.write_all(pregunta.as_bytes());
                    let (mut linea, mut b) = (Vec::new(), [0]);
                    while !linea.ends_with(b"\r\n") {
                        // La prueba puede cortar sin contestar.
                        if cliente.read_exact(&mut b).is_err() {
                            break;
                        }
                        linea.push(b[0]);
                    }
                    String::from_utf8(linea).unwrap().trim().to_owned()
                };
                let datos = (leer("srv login: "), leer("Password: "));
                let entra = datos == ("ana".into(), "secreta".into());
                let respuesta = if entra {
                    "\r\nsrv> "
                } else {
                    "\r\nLogin incorrect\r\n"
                };
                let _ = cliente.write_all(respuesta.as_bytes());
                let _ = cliente.read(&mut [0; 16]);
            }
        });
        puerto
    }

    #[test]
    fn entra_solo_y_la_clave_no_se_ve() {
        let acceso = Acceso::nuevo("ana", Some("secreta".into()));
        let puerto = servidor_con_clave();
        let sesion = SesionPty::telnet("127.0.0.1", puerto, acceso, 90, 30, |_| {}).unwrap();
        let texto = leer_hasta(&sesion, "srv> ");
        assert!(texto.contains("login: ana"), "{texto}");
        assert!(!texto.contains("secreta"), "{texto}");
    }

    #[test]
    fn la_prueba_dice_si_pide_clave_y_si_la_acepta() {
        let probar = |puerto, usuario, clave: Option<&str>| {
            let acceso = Acceso::nuevo(usuario, clave.map(str::to_owned));
            probar_telnet("127.0.0.1", puerto, acceso)
        };
        let puerto = servidor_con_clave();
        assert_eq!(probar(puerto, "ana", None).1, "Pide contraseña.");
        assert_eq!(probar(puerto, "ana", Some("mala")).0, Some(false));

        let abierto = TcpListener::bind("127.0.0.1:0").unwrap();
        let puerto = abierto.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut cliente, _) = abierto.accept().unwrap();
            cliente.write_all(b"Bienvenido\r\nrouter> ").unwrap();
            let _ = cliente.read(&mut [0; 16]);
        });
        assert_eq!(probar(puerto, "", None).0, Some(true));
    }

    #[test]
    fn un_puerto_que_no_existe_explica_el_error_y_termina() {
        let sesion = SesionPty::serie("krust-puerto-inexistente", 9_600, |_| {}).unwrap();
        assert!(leer_hasta(&sesion, "[fin]").contains("No se pudo abrir"));
    }
}
