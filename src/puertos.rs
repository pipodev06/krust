//! Puertos en los que los programas de este equipo esperan conexiones. Solo se miran al pedirlo: es
//! una consulta al sistema, sin enviar nada por la red.

use std::collections::{BTreeMap, HashMap};

use crate::monitor;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Protocolo {
    Tcp,
    Udp,
}

/// Lo que dice el sistema de cada uno.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Escucha {
    protocolo: Protocolo,
    puerto: u16,
    /// `None` si el sistema no deja ver de quién es.
    pid: Option<u32>,
    /// Admite conexiones de otros equipos, no solo de este.
    en_red: bool,
}

#[derive(Clone)]
pub struct Puerto {
    pub protocolo: Protocolo,
    pub numero: u16,
    pub en_red: bool,
    pub proceso: Option<monitor::Medido>,
}

pub fn buscar() -> Result<Vec<Puerto>, String> {
    let escuchas = juntar(sistema::escuchas()?);
    let procesos: HashMap<u32, monitor::Medido> = monitor::en_marcha()
        .into_iter()
        .map(|p| (p.pid, p))
        .collect();
    let puerto = |e: Escucha| Puerto {
        protocolo: e.protocolo,
        numero: e.puerto,
        en_red: e.en_red,
        proceso: e.pid.and_then(|pid| procesos.get(&pid).cloned()),
    };
    Ok(escuchas.into_iter().map(puerto).collect())
}

/// Un programa suele abrir el mismo puerto varias veces, con IPv4 y con IPv6: queda en una fila.
fn juntar(escuchas: Vec<Escucha>) -> Vec<Escucha> {
    let mut juntas = BTreeMap::new();
    for e in escuchas {
        let en_red = juntas
            .entry((e.puerto, e.protocolo, e.pid))
            .or_insert(false);
        *en_red |= e.en_red;
    }
    let escucha = |((puerto, protocolo, pid), en_red)| Escucha {
        protocolo,
        puerto,
        pid,
        en_red,
    };
    juntas.into_iter().map(escucha).collect()
}

#[cfg(windows)]
mod sistema {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::{Escucha, Protocolo};

    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetExtendedTcpTable(
            tabla: *mut u32,
            tamano: *mut u32,
            ordenada: i32,
            familia: u32,
            clase: u32,
            reservado: u32,
        ) -> u32;
        fn GetExtendedUdpTable(
            tabla: *mut u32,
            tamano: *mut u32,
            ordenada: i32,
            familia: u32,
            clase: u32,
            reservado: u32,
        ) -> u32;
    }

    const IPV4: u32 = 2;
    const IPV6: u32 = 23;

    /// Cuántos enteros de 32 bits ocupa una fila y en cuáles están el puerto y el PID. La dirección
    /// de este equipo va en `direccion`.
    struct Forma {
        largo: usize,
        direccion: usize,
        puerto: usize,
        pid: usize,
    }

    pub fn escuchas() -> Result<Vec<Escucha>, String> {
        // `MIB_TCPROW_OWNER_PID`, `MIB_TCP6ROW_OWNER_PID` y sus parejas de UDP.
        let forma = |largo, direccion, puerto, pid| Forma {
            largo,
            direccion,
            puerto,
            pid,
        };
        let tablas = [
            (Protocolo::Tcp, IPV4, forma(6, 1, 2, 5)),
            (Protocolo::Tcp, IPV6, forma(14, 0, 5, 13)),
            (Protocolo::Udp, IPV4, forma(3, 0, 1, 2)),
            (Protocolo::Udp, IPV6, forma(7, 0, 5, 6)),
        ];
        let mut todas = Vec::new();
        for (protocolo, familia, forma) in tablas {
            let datos = tabla(protocolo, familia).map_err(|codigo| {
                format!("Windows no dio la lista de puertos (error {codigo}).")
            })?;
            todas.extend(leer(&datos, protocolo, familia, &forma));
        }
        Ok(todas)
    }

    fn tabla(protocolo: Protocolo, familia: u32) -> Result<Vec<u32>, u32> {
        /// Solo los que escuchan, con su PID.
        const TCP_QUE_ESCUCHAN: u32 = 3;
        const UDP_CON_PID: u32 = 1;
        const NO_CABE: u32 = 122;
        let mut datos = vec![0u32; 4 << 10];
        // Puede crecer entre una consulta y otra.
        for _ in 0..5 {
            let mut tamano = size_of_val(datos.as_slice()) as u32;
            let puntero = datos.as_mut_ptr();
            // SAFETY: el tamaño es el del vector, así que el sistema no escribe fuera de él.
            let estado = unsafe {
                match protocolo {
                    Protocolo::Tcp => {
                        GetExtendedTcpTable(puntero, &mut tamano, 0, familia, TCP_QUE_ESCUCHAN, 0)
                    }
                    Protocolo::Udp => {
                        GetExtendedUdpTable(puntero, &mut tamano, 0, familia, UDP_CON_PID, 0)
                    }
                }
            };
            match estado {
                0 => return Ok(datos),
                NO_CABE => datos.resize(tamano as usize / 4 + (1 << 10), 0),
                otro => return Err(otro),
            }
        }
        Err(NO_CABE)
    }

    /// El primer entero dice cuántas filas hay.
    fn leer(datos: &[u32], protocolo: Protocolo, familia: u32, forma: &Forma) -> Vec<Escucha> {
        let Some((&cuantas, filas)) = datos.split_first() else {
            return Vec::new();
        };
        let filas = filas.chunks_exact(forma.largo).take(cuantas as usize);
        filas
            .map(|fila| {
                // Las direcciones y los puertos van en el orden de bytes de la red.
                let local = if familia == IPV4 {
                    Ipv4Addr::from(fila[forma.direccion].to_ne_bytes()).is_loopback()
                } else {
                    let mut bytes = [0; 16];
                    for (n, parte) in fila[forma.direccion..][..4].iter().enumerate() {
                        bytes[n * 4..][..4].copy_from_slice(&parte.to_ne_bytes());
                    }
                    Ipv6Addr::from(bytes).to_canonical().is_loopback()
                };
                Escucha {
                    protocolo,
                    puerto: u16::from_be(fila[forma.puerto] as u16),
                    pid: Some(fila[forma.pid]),
                    en_red: !local,
                }
            })
            .collect()
    }
}

#[cfg(target_os = "linux")]
mod sistema {
    use std::collections::HashMap;

    use super::{Escucha, Protocolo};

    pub fn escuchas() -> Result<Vec<Escucha>, String> {
        let duenos = duenos();
        let mut todas = Vec::new();
        for (archivo, protocolo) in [
            ("tcp", Protocolo::Tcp),
            ("tcp6", Protocolo::Tcp),
            ("udp", Protocolo::Udp),
            ("udp6", Protocolo::Udp),
        ] {
            match std::fs::read_to_string(format!("/proc/net/{archivo}")) {
                Ok(texto) => {
                    let lineas = texto.lines().skip(1);
                    todas.extend(lineas.filter_map(|l| leer(l, protocolo, &duenos)));
                }
                // Sin IPv6 no existen los suyos.
                Err(_) if archivo.ends_with('6') => {}
                Err(e) => return Err(format!("No se pudo leer /proc/net/{archivo}: {e}")),
            }
        }
        Ok(todas)
    }

    /// Qué proceso tiene cada conexión, por su número. Los de otros usuarios no se dejan ver.
    fn duenos() -> HashMap<u64, u32> {
        let mut duenos = HashMap::new();
        let procesos = std::fs::read_dir("/proc").into_iter().flatten().flatten();
        for proceso in procesos {
            let Some(pid) = proceso.file_name().to_str().and_then(|n| n.parse().ok()) else {
                continue;
            };
            let abiertos = std::fs::read_dir(proceso.path().join("fd"));
            for abierto in abiertos.into_iter().flatten().flatten() {
                let numero = std::fs::read_link(abierto.path()).ok().and_then(|r| {
                    let texto = r.to_str()?.strip_prefix("socket:[")?;
                    texto.strip_suffix(']')?.parse().ok()
                });
                if let Some(numero) = numero {
                    duenos.entry(numero).or_insert(pid);
                }
            }
        }
        duenos
    }

    /// Una línea de `/proc/net/tcp`: `0: 0100007F:0CEA 00000000:0000 0A … uid … inodo`.
    fn leer(linea: &str, protocolo: Protocolo, duenos: &HashMap<u64, u32>) -> Option<Escucha> {
        let campos: Vec<&str> = linea.split_whitespace().collect();
        let (direccion, puerto) = campos.get(1)?.split_once(':')?;
        // Un TCP que escucha, o un UDP sin otro extremo.
        let estado = match protocolo {
            Protocolo::Tcp => "0A",
            Protocolo::Udp => "07",
        };
        if *campos.get(3)? != estado {
            return None;
        }
        // Cada grupo de 32 bits va con sus bytes al revés.
        let local = match direccion.len() {
            8 => direccion.ends_with("7F"),
            _ => {
                direccion == "00000000000000000000000001000000"
                    || (direccion.starts_with("0000000000000000FFFF0000")
                        && direccion.ends_with("7F"))
            }
        };
        Some(Escucha {
            protocolo,
            puerto: u16::from_str_radix(puerto, 16).ok()?,
            pid: campos
                .get(9)?
                .parse()
                .ok()
                .and_then(|n: u64| duenos.get(&n).copied()),
            en_red: !local,
        })
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod sistema {
    use super::Escucha;

    pub fn escuchas() -> Result<Vec<Escucha>, String> {
        Err("En este sistema todavía no se pueden ver los puertos.".to_owned())
    }
}

#[cfg(test)]
mod pruebas {
    use std::net::{TcpListener, UdpSocket};

    use super::*;

    #[test]
    fn encuentra_los_puertos_de_este_proceso_y_dice_si_se_ven_en_la_red() {
        let local = TcpListener::bind("127.0.0.1:0").unwrap();
        let local_6 = TcpListener::bind("[::1]:0").ok();
        let udp = UdpSocket::bind("0.0.0.0:0").unwrap();
        let puertos = buscar().unwrap();
        let ver = |protocolo, numero| {
            let mut suyos = puertos.iter().filter(|p| {
                let pid = p.proceso.as_ref().map(|p| p.pid);
                (p.protocolo, p.numero, pid) == (protocolo, numero, Some(std::process::id()))
            });
            suyos.next().map(|p| p.en_red)
        };
        let puerto = local.local_addr().unwrap().port();
        assert_eq!(ver(Protocolo::Tcp, puerto), Some(false));
        if let Some(local_6) = local_6 {
            let puerto = local_6.local_addr().unwrap().port();
            assert_eq!(ver(Protocolo::Tcp, puerto), Some(false));
        }
        let puerto = udp.local_addr().unwrap().port();
        assert_eq!(ver(Protocolo::Udp, puerto), Some(true));
    }

    #[test]
    fn un_puerto_abierto_a_la_red_por_una_via_se_muestra_como_tal() {
        let e = |pid, en_red| Escucha {
            protocolo: Protocolo::Tcp,
            puerto: 80,
            pid,
            en_red,
        };
        let juntas = juntar(vec![e(Some(1), true), e(Some(1), false), e(Some(2), false)]);
        assert_eq!(juntas, [e(Some(1), true), e(Some(2), false)]);
    }
}
