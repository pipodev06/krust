//! Terminales que no son un programa de este equipo: servidores telnet y puertos serie.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use super::telnet::Telnet;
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
    /// Para mostrar lo que se escribe cuando el servidor no hace eco.
    eco: Mutex<Entrega>,
}

fn tomar<T>(candado: &Mutex<T>) -> MutexGuard<'_, T> {
    candado.lock().unwrap_or_else(PoisonError::into_inner)
}

impl EnlaceTelnet {
    /// Convierte lo escrito en lo que espera el servidor.
    pub fn enviar(&self, bytes: &[u8]) -> Vec<u8> {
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
    }
    let _ = lector.shutdown(Shutdown::Both);
    Ok(())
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
        let mut sesion = SesionPty::telnet("127.0.0.1", puerto, 90, 30, |_| {}).unwrap();
        let inicio = leer_hasta(&sesion, "clave: ");
        assert!(inicio.contains("no cifra"));
        sesion.escribir(b"hola\r");
        assert!(leer_hasta(&sesion, "[fin]").ends_with("[fin]"));
        let recibido = hilo.join().unwrap();
        let tamano = [255, 250, 31, 0, 90, 0, 30, 255, 240];
        assert!(recibido.windows(tamano.len()).any(|v| v == tamano));
    }

    #[test]
    fn un_puerto_que_no_existe_explica_el_error_y_termina() {
        let sesion = SesionPty::serie("krust-puerto-inexistente", 9_600, |_| {}).unwrap();
        assert!(leer_hasta(&sesion, "[fin]").contains("No se pudo abrir"));
    }
}
