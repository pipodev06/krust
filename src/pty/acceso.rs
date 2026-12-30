//! Entrar en un servidor telnet: reconoce cuándo pide el usuario o la contraseña y los contesta una
//! sola vez. No hace entrada ni salida.

use std::time::{Duration, Instant};

/// Después de esto, lo que parezca una pregunta ya no es la de entrada.
const PLAZO: Duration = Duration::from_secs(60);
/// Lo que se mira de la última línea, como mucho.
const LARGO: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pide {
    Usuario,
    Clave,
}

/// La última línea recibida, sin colores. Una pregunta queda ahí, sin salto de línea.
#[derive(Default)]
pub struct UltimaLinea {
    bytes: Vec<u8>,
    en_secuencia: bool,
}

impl UltimaLinea {
    pub fn agregar(&mut self, texto: &[u8]) {
        for &b in texto {
            match b {
                0x1b => self.en_secuencia = true,
                b'[' if self.en_secuencia => {}
                _ if self.en_secuencia => self.en_secuencia = !(0x40..=0x7e).contains(&b),
                b'\r' | b'\n' => self.bytes.clear(),
                b if b < 0x20 => {}
                b if self.bytes.len() < LARGO => self.bytes.push(b),
                _ => {}
            }
        }
    }

    pub fn texto(&self) -> String {
        String::from_utf8_lossy(&self.bytes).trim().to_owned()
    }

    pub fn pide(&self) -> Option<Pide> {
        let linea = self.texto().to_lowercase();
        let pregunta = linea.strip_suffix([':', '?'])?.trim_end();
        // «contrase» vale también si la ñ llega en otra codificación.
        let de_clave = ["password", "passwd", "passcode", "contrase", "clave"];
        let de_usuario = ["login", "username", "user name", "user", "usuario"];
        if de_clave.iter().any(|p| pregunta.contains(p)) {
            Some(Pide::Clave)
        } else if de_usuario.iter().any(|p| pregunta.ends_with(p)) && !pregunta.starts_with("last")
        {
            Some(Pide::Usuario)
        } else {
            None
        }
    }
}

/// Lo que hay que enviar. Va sin mostrar: la contraseña no debe verse.
#[derive(PartialEq, Eq)]
pub enum Contestacion {
    Usuario(String),
    Clave(String),
}

pub struct Acceso {
    /// Se vacían al enviarse: si el servidor los rechaza, no se insiste.
    usuario: Option<String>,
    clave: Option<String>,
    linea: UltimaLinea,
    desde: Instant,
}

impl Acceso {
    pub fn nuevo(usuario: &str, clave: Option<String>) -> Self {
        // Un salto de línea en medio contestaría también lo que siga.
        let limpio = |t: &str| t.chars().filter(|c| !c.is_control()).collect::<String>();
        let con_algo = |t: String| (!t.is_empty()).then_some(t);
        Self {
            usuario: con_algo(limpio(usuario.trim())),
            clave: clave.and_then(|c| con_algo(limpio(&c))),
            linea: UltimaLinea::default(),
            desde: Instant::now(),
        }
    }

    /// Lo que se contesta a lo recién recibido, si es una pregunta y hay con qué.
    pub fn contestar(&mut self, recibido: &[u8]) -> Option<Contestacion> {
        self.linea.agregar(recibido);
        if self.desde.elapsed() > PLAZO {
            self.olvidar();
        }
        match self.linea.pide()? {
            Pide::Usuario => self.usuario.take().map(Contestacion::Usuario),
            Pide::Clave => {
                let clave = self.clave.take().map(Contestacion::Clave);
                // Después de la contraseña ya no toca el usuario.
                self.usuario = None;
                clave
            }
        }
    }

    /// El usuario escribe: sigue él.
    pub fn olvidar(&mut self) {
        self.usuario = None;
        self.clave = None;
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn pide(texto: &str) -> Option<Pide> {
        let mut linea = UltimaLinea::default();
        linea.agregar(texto.as_bytes());
        linea.pide()
    }

    #[test]
    fn reconoce_las_preguntas_habituales_y_nada_mas() {
        for si in [
            "Ubuntu 24.04\r\nsrv login: ",
            "Username:",
            "\x1b[1mUser name :\x1b[0m",
            "Usuario: ",
        ] {
            assert_eq!(pide(si), Some(Pide::Usuario), "{si:?}");
        }
        for si in ["Password: ", "Password for ana:", "Contraseña:", "Clave: "] {
            assert_eq!(pide(si), Some(Pide::Clave), "{si:?}");
        }
        for no in [
            "Password:\r\n",
            "Last login: ",
            "Last login: Mon Dec 28",
            "router>",
            "password",
            "",
        ] {
            assert_eq!(pide(no), None, "{no:?}");
        }
    }

    #[test]
    fn contesta_una_sola_vez_aunque_la_pregunta_llegue_partida() {
        let mut acceso = Acceso::nuevo(" ana ", Some("a\r\nb".into()));
        assert!(acceso.contestar(b"srv log").is_none());
        assert!(acceso.contestar(b"in: ") == Some(Contestacion::Usuario("ana".into())));
        assert!(acceso.contestar(b"ana\r\nPassword: ") == Some(Contestacion::Clave("ab".into())));
        assert!(
            acceso
                .contestar(b"\r\nLogin incorrect\r\nlogin: ")
                .is_none()
        );
        assert!(acceso.contestar(b"\r\nPassword: ").is_none());

        let mut acceso = Acceso::nuevo("ana", Some("x".into()));
        acceso.olvidar();
        assert!(acceso.contestar(b"Password: ").is_none());
    }
}
