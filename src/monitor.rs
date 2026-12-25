//! CPU y memoria de los procesos del equipo. Solo mide cuando se le pide.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Un proceso en el momento de medir.
#[derive(Clone, Default)]
pub struct Medido {
    pub pid: u32,
    pub padre: u32,
    pub nombre: String,
    /// Cuándo empezó, en la unidad de cada sistema: con el PID, lo distingue de otro que lo reutilice.
    pub inicio: u64,
    /// Procesador usado desde que empezó.
    cpu: Duration,
    /// En bytes.
    pub memoria: u64,
}

pub struct Muestra {
    cuando: Instant,
    procesos: Vec<Medido>,
    /// Memoria usada y total del equipo, en bytes.
    pub memoria: Option<(u64, u64)>,
}

/// Lo que gasta un proceso entre dos muestras.
#[derive(Clone)]
pub struct Uso {
    pub proceso: Medido,
    /// Porcentaje de todo el procesador.
    pub cpu: f32,
}

impl Muestra {
    pub fn tomar() -> Self {
        Self {
            cuando: Instant::now(),
            procesos: sistema::procesos(),
            memoria: sistema::memoria(),
        }
    }

    pub fn edad(&self) -> Duration {
        self.cuando.elapsed()
    }

    /// Lo gastado desde `antes`. Un proceso nuevo cuenta desde cero.
    pub fn desde(&self, antes: &Self) -> Vec<Uso> {
        let nucleos = std::thread::available_parallelism().map_or(1, usize::from);
        let tiempo = self.cuando.duration_since(antes.cuando).as_secs_f32() * nucleos as f32;
        let anteriores: HashMap<_, _> = antes
            .procesos
            .iter()
            .map(|p| ((p.pid, p.inicio), p.cpu))
            .collect();
        let uso = |p: &Medido| {
            let previo = anteriores.get(&(p.pid, p.inicio)).copied();
            let gastado = p.cpu.saturating_sub(previo.unwrap_or_default());
            let cpu = gastado.as_secs_f32() / tiempo.max(0.001) * 100.0;
            Uso {
                proceso: p.clone(),
                cpu: cpu.min(100.0),
            }
        };
        self.procesos.iter().map(uso).collect()
    }
}

/// Terminal a la que pertenece cada proceso: la del antepasado más cercano que sea una de `raices`.
pub fn duenos<'a>(usos: &[Uso], raices: &'a [(u32, String)]) -> HashMap<u32, &'a (u32, String)> {
    /// Más niveles que cualquier cadena real de procesos.
    const NIVELES: usize = 64;
    let por_pid: HashMap<u32, &Medido> = usos.iter().map(|u| (u.proceso.pid, &u.proceso)).collect();
    let mut duenos = HashMap::new();
    for uso in usos {
        let mut actual = &uso.proceso;
        for _ in 0..NIVELES {
            if let Some(raiz) = raices.iter().find(|(pid, _)| *pid == actual.pid) {
                duenos.insert(uso.proceso.pid, raiz);
                break;
            }
            match por_pid.get(&actual.padre) {
                // Un «padre» más joven es otro proceso que reutilizó su número.
                Some(padre) if padre.pid != actual.pid && padre.inicio <= actual.inicio => {
                    actual = padre;
                }
                _ => break,
            }
        }
    }
    duenos
}

/// Detenerlos apaga o bloquea el equipo, o cierra el propio Krust.
pub fn es_intocable(proceso: &Medido) -> bool {
    const DEL_SISTEMA: [&str; 15] = [
        "system",
        "registry",
        "memory compression",
        "secure system",
        "smss",
        "csrss",
        "wininit",
        "winlogon",
        "services",
        "lsass",
        "svchost",
        "dwm",
        "systemd",
        "launchd",
        "kernel_task",
    ];
    let nombre = proceso.nombre.to_lowercase();
    let nombre = nombre.strip_suffix(".exe").unwrap_or(&nombre);
    proceso.pid <= 4 || proceso.pid == std::process::id() || DEL_SISTEMA.contains(&nombre)
}

/// Termina el proceso, si sigue siendo el mismo que se midió.
pub fn detener(proceso: &Medido) -> Result<(), String> {
    if es_intocable(proceso) {
        return Err(format!("{} es del sistema.", proceso.nombre));
    }
    sistema::detener(proceso)
}

#[cfg(all(windows, target_pointer_width = "64"))]
mod sistema {
    use std::time::Duration;

    use super::Medido;

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQuerySystemInformation(
            clase: u32,
            datos: *mut u64,
            tamano: u32,
            usado: *mut u32,
        ) -> i32;
    }

    /// `MEMORYSTATUSEX`.
    #[repr(C)]
    #[derive(Default)]
    struct Memoria {
        tamano: u32,
        _carga: u32,
        total: u64,
        libre: u64,
        _otros: [u64; 5],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(memoria: *mut Memoria) -> i32;
        fn OpenProcess(permiso: u32, heredar: i32, pid: u32) -> isize;
        fn GetProcessTimes(
            proceso: isize,
            inicio: *mut u64,
            fin: *mut u64,
            nucleo: *mut u64,
            usuario: *mut u64,
        ) -> i32;
        fn TerminateProcess(proceso: isize, codigo: u32) -> i32;
        fn CloseHandle(objeto: isize) -> i32;
    }

    /// Windows cuenta en unidades de 100 ns.
    fn duracion(unidades: u64) -> Duration {
        Duration::from_nanos(unidades.saturating_mul(100))
    }

    /// Todos en una sola consulta, sin abrir cada proceso.
    pub fn procesos() -> Vec<Medido> {
        const PROCESOS: u32 = 5;
        const NO_CABE: i32 = 0xC000_0004_u32 as i32;
        let mut datos = vec![0u64; 128 << 10];
        loop {
            let tamano = size_of_val(datos.as_slice()) as u32;
            let mut usado = 0;
            // SAFETY: el tamaño es el del vector, así que el sistema no escribe fuera de él.
            let estado = unsafe {
                NtQuerySystemInformation(PROCESOS, datos.as_mut_ptr(), tamano, &mut usado)
            };
            match estado {
                0 => return leer(&datos),
                // Pueden aparecer procesos entre una consulta y otra: se pide de más.
                NO_CABE if datos.len() < 8 << 20 => {
                    let nuevo = (usado as usize / 8 + (16 << 10)).max(datos.len() * 2);
                    datos.resize(nuevo, 0);
                }
                _ => return Vec::new(),
            }
        }
    }

    /// Recorre la lista de `SYSTEM_PROCESS_INFORMATION`. Las posiciones son en bytes.
    fn leer(datos: &[u64]) -> Vec<Medido> {
        let base = datos.as_ptr() as usize;
        let u64_en = |i: usize| datos.get(i / 8).copied().unwrap_or(0);
        let u32_en = |i: usize| (u64_en(i) >> (i % 8 * 8)) as u32;
        let u16_en = |i: usize| (u64_en(i) >> (i % 8 * 8)) as u16;
        let mut procesos = Vec::new();
        let mut aqui = 0;
        loop {
            let pid = u64_en(aqui + 80) as u32;
            let letras = usize::from(u16_en(aqui + 56)) / 2;
            let texto = (u64_en(aqui + 64) as usize).wrapping_sub(base);
            let nombre: Vec<u16> = (0..letras)
                .map(|n| u16_en(texto.wrapping_add(n * 2)))
                .collect();
            // El 0 es el tiempo libre del procesador.
            if pid != 0 {
                procesos.push(Medido {
                    pid,
                    padre: u64_en(aqui + 88) as u32,
                    nombre: String::from_utf16_lossy(&nombre),
                    inicio: u64_en(aqui + 32),
                    cpu: duracion(u64_en(aqui + 40).saturating_add(u64_en(aqui + 48))),
                    // La privada, como el Administrador de tareas.
                    memoria: u64_en(aqui + 8),
                });
            }
            match u32_en(aqui) as usize {
                0 => return procesos,
                siguiente => aqui += siguiente,
            }
            if aqui / 8 >= datos.len() {
                return procesos;
            }
        }
    }

    pub fn memoria() -> Option<(u64, u64)> {
        let mut memoria = Memoria {
            tamano: size_of::<Memoria>() as u32,
            ..Default::default()
        };
        // SAFETY: `Memoria` tiene la disposición de `MEMORYSTATUSEX` y lleva su tamaño.
        let leida = unsafe { GlobalMemoryStatusEx(&mut memoria) } != 0;
        leida.then(|| (memoria.total.saturating_sub(memoria.libre), memoria.total))
    }

    pub fn detener(proceso: &Medido) -> Result<(), String> {
        const TERMINAR_Y_CONSULTAR: u32 = 0x1 | 0x1000;
        // SAFETY: las cuatro fechas son variables propias; el proceso se comprueba antes de usarlo y
        // se cierra una vez.
        unsafe {
            let abierto = OpenProcess(TERMINAR_Y_CONSULTAR, 0, proceso.pid);
            if abierto == 0 {
                return Err(format!(
                    "Windows no permite detener {}. Puede que ya terminara o que haga falta ser \
                     administrador.",
                    proceso.nombre
                ));
            }
            let (mut inicio, mut fin, mut nucleo, mut usuario) = (0, 0, 0, 0);
            let leido =
                GetProcessTimes(abierto, &mut inicio, &mut fin, &mut nucleo, &mut usuario) != 0;
            let resultado = if !leido || inicio != proceso.inicio {
                Err(format!("{} ya había terminado.", proceso.nombre))
            } else if TerminateProcess(abierto, 1) == 0 {
                Err(format!("Windows no permite detener {}.", proceso.nombre))
            } else {
                Ok(())
            };
            CloseHandle(abierto);
            resultado
        }
    }
}

#[cfg(not(all(windows, target_pointer_width = "64")))]
mod sistema {
    use std::process::Command;
    use std::time::Duration;

    use super::Medido;

    #[cfg(target_os = "linux")]
    pub fn procesos() -> Vec<Medido> {
        let Ok(carpetas) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        carpetas
            .flatten()
            .filter_map(|c| leer(c.file_name().to_str()?.parse().ok()?))
            .collect()
    }

    #[cfg(target_os = "linux")]
    fn leer(pid: u32) -> Option<Medido> {
        let texto = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // El nombre va entre paréntesis y puede contener espacios y otros paréntesis.
        let (antes, despues) = texto.rsplit_once(')')?;
        let campos: Vec<&str> = despues.split_whitespace().collect();
        let numero = |n: usize| campos.get(n).and_then(|c| c.parse::<u64>().ok());
        let estado = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let memoria = en_kib(&estado, "VmRSS:").unwrap_or(0);
        Some(Medido {
            pid,
            padre: numero(1)? as u32,
            nombre: antes.split_once('(')?.1.to_owned(),
            inicio: numero(19)?,
            // El núcleo da estos tiempos en centésimas de segundo.
            cpu: Duration::from_millis((numero(11)? + numero(12)?) * 10),
            memoria,
        })
    }

    /// Valor en bytes de una línea como `VmRSS:   1234 kB`.
    #[cfg(target_os = "linux")]
    fn en_kib(texto: &str, campo: &str) -> Option<u64> {
        let linea = texto.lines().find_map(|l| l.strip_prefix(campo))?;
        let kib: u64 = linea.split_whitespace().next()?.parse().ok()?;
        Some(kib * 1024)
    }

    #[cfg(target_os = "linux")]
    pub fn memoria() -> Option<(u64, u64)> {
        let texto = std::fs::read_to_string("/proc/meminfo").ok()?;
        let total = en_kib(&texto, "MemTotal:")?;
        Some((
            total.saturating_sub(en_kib(&texto, "MemAvailable:")?),
            total,
        ))
    }

    #[cfg(not(target_os = "linux"))]
    pub fn procesos() -> Vec<Medido> {
        let salida = Command::new("ps")
            // Cada columna por separado: en macOS, lo que sigue a un `=` es el título hasta el final.
            .arg("-A")
            .args(["-o", "pid=", "-o", "ppid=", "-o", "rss="])
            .args(["-o", "time=", "-o", "comm="])
            // Sin esto, los decimales salen con coma en algunos idiomas.
            .env("LC_ALL", "C")
            .output();
        let Ok(salida) = salida else {
            return Vec::new();
        };
        let texto = String::from_utf8_lossy(&salida.stdout);
        texto.lines().filter_map(leer).collect()
    }

    #[cfg(not(target_os = "linux"))]
    fn leer(linea: &str) -> Option<Medido> {
        let mut campos = linea.split_whitespace();
        let pid = campos.next()?.parse().ok()?;
        let padre = campos.next()?.parse().ok()?;
        let kib: u64 = campos.next()?.parse().ok()?;
        // `minutos:segundos.centésimas`, con horas delante si hace falta.
        let cpu = campos.next()?.split(':').try_fold(0.0, |total, parte| {
            parte.parse::<f64>().ok().map(|n| total * 60.0 + n)
        })?;
        let ruta = campos.collect::<Vec<_>>().join(" ");
        Some(Medido {
            pid,
            padre,
            nombre: ruta.rsplit('/').next()?.to_owned(),
            inicio: 0,
            cpu: Duration::try_from_secs_f64(cpu).ok()?,
            memoria: kib * 1024,
        })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn memoria() -> Option<(u64, u64)> {
        None
    }

    pub fn detener(proceso: &Medido) -> Result<(), String> {
        let sigue = procesos().iter().any(|p| {
            p.pid == proceso.pid && p.inicio == proceso.inicio && p.nombre == proceso.nombre
        });
        if !sigue {
            return Err(format!("{} ya había terminado.", proceso.nombre));
        }
        // Con TERM el programa puede cerrar bien.
        let orden = Command::new("kill").arg(proceso.pid.to_string()).output();
        match orden {
            Ok(salida) if salida.status.success() => Ok(()),
            _ => Err(format!("El sistema no permite detener {}.", proceso.nombre)),
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn proceso(pid: u32, padre: u32, inicio: u64) -> Uso {
        Uso {
            proceso: Medido {
                pid,
                padre,
                inicio,
                ..Default::default()
            },
            cpu: 0.0,
        }
    }

    #[test]
    fn cada_proceso_va_con_su_terminal() {
        let usos = [
            proceso(10, 1, 5),
            proceso(11, 10, 6),
            proceso(12, 11, 7),
            // Dice ser hijo del 12, pero es anterior: el número se reutilizó.
            proceso(13, 12, 3),
            proceso(14, 99, 9),
        ];
        let raices = [(10, "krust".to_owned())];
        let duenos = duenos(&usos, &raices);
        let mut pids: Vec<_> = duenos.into_keys().collect();
        pids.sort_unstable();
        assert_eq!(pids, [10, 11, 12]);
    }

    #[test]
    fn mide_este_mismo_proceso() {
        let antes = Muestra::tomar();
        let fin = Instant::now() + Duration::from_millis(300);
        while Instant::now() < fin {
            std::hint::black_box(0);
        }
        let usos = Muestra::tomar().desde(&antes);
        let propio = usos.iter().find(|u| u.proceso.pid == std::process::id());
        let propio = propio.expect("este proceso está en la lista");
        assert!(propio.cpu > 0.0 && propio.proceso.memoria > 1 << 20);
        assert!(!propio.proceso.nombre.is_empty());
        assert!(detener(&propio.proceso).is_err());
    }
}
