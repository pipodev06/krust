//! Hosts definidos en `~/.ssh/config`, para ofrecerlos como perfiles de terminal.

/// Alias de las líneas `Host` sin comodines, en el orden en que aparecen y sin repetir.
/// No sigue `Include` ni `Match`: se leen solo las líneas del propio archivo.
pub fn hosts_de_texto(texto: &str) -> Vec<String> {
    let mut hosts: Vec<String> = Vec::new();
    for linea in texto.lines() {
        let linea = linea.split('#').next().unwrap_or("").trim();
        let mut partes = linea.splitn(2, |c: char| c.is_whitespace() || c == '=');
        let clave = partes.next().unwrap_or("");
        if !clave.eq_ignore_ascii_case("host") {
            continue;
        }
        let valores = partes
            .next()
            .unwrap_or("")
            .trim_start_matches(['=', ' ', '\t']);
        for alias in valores.split_whitespace() {
            let alias = alias.trim_matches('"');
            let valido = !alias.is_empty()
                && !alias.contains(['*', '?', '!'])
                && !alias.starts_with('-')
                && !alias.chars().any(char::is_control);
            if valido && !hosts.iter().any(|h| h == alias) {
                hosts.push(alias.to_owned());
            }
        }
    }
    hosts
}

/// Profundidad máxima de `Include` anidados, para no caer en ciclos.
const PROFUNDIDAD_MAXIMA: u8 = 5;

/// ¿Coincide el nombre con un patrón que admite `*` y `?`?
fn coincide(patron: &[char], nombre: &[char]) -> bool {
    match (patron.first(), nombre.first()) {
        (None, None) => true,
        (Some('*'), _) => {
            coincide(&patron[1..], nombre) || (!nombre.is_empty() && coincide(patron, &nombre[1..]))
        }
        (Some('?'), Some(_)) => coincide(&patron[1..], &nombre[1..]),
        (Some(p), Some(n)) if p == n => coincide(&patron[1..], &nombre[1..]),
        _ => false,
    }
}

/// Archivos a los que apunta un patrón de `Include`: relativo a `base` (la carpeta `.ssh`),
/// absoluto o con `~`. Solo admite comodines en el nombre del archivo, no en las carpetas.
fn archivos_de_include(patron: &str, base: &std::path::Path) -> Vec<std::path::PathBuf> {
    let patron = patron.trim_matches('"');
    let ruta = if let Some(resto) = patron.strip_prefix("~/") {
        match std::env::home_dir() {
            Some(inicio) => inicio.join(resto),
            None => return Vec::new(),
        }
    } else if std::path::Path::new(patron).is_absolute() {
        std::path::PathBuf::from(patron)
    } else {
        base.join(patron)
    };
    let Some(nombre) = ruta.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return Vec::new();
    };
    if !nombre.contains(['*', '?']) {
        return vec![ruta];
    }
    let (Some(carpeta), patron_nombre) = (ruta.parent(), nombre.chars().collect::<Vec<_>>()) else {
        return Vec::new();
    };
    let mut encontrados: Vec<_> = std::fs::read_dir(carpeta)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n: Vec<char> = e.file_name().to_string_lossy().chars().collect();
            coincide(&patron_nombre, &n)
        })
        .map(|e| e.path())
        .collect();
    encontrados.sort();
    encontrados
}

/// Texto de un archivo de configuración con las líneas `Include` reemplazadas por el contenido
/// de los archivos que nombran, como lo lee `ssh`.
pub fn texto_con_includes(
    ruta: &std::path::Path,
    base: &std::path::Path,
    profundidad: u8,
) -> String {
    let Ok(texto) = std::fs::read_to_string(ruta) else {
        return String::new();
    };
    let mut resultado = String::new();
    for linea in texto.lines() {
        let limpia = linea.split('#').next().unwrap_or("").trim();
        let mut partes = limpia.splitn(2, |c: char| c.is_whitespace() || c == '=');
        let es_include = partes
            .next()
            .is_some_and(|c| c.eq_ignore_ascii_case("include"));
        if es_include && profundidad < PROFUNDIDAD_MAXIMA {
            let valores = partes
                .next()
                .unwrap_or("")
                .trim_start_matches(['=', ' ', '\t']);
            for patron in valores.split_whitespace() {
                for archivo in archivos_de_include(patron, base) {
                    resultado.push_str(&texto_con_includes(&archivo, base, profundidad + 1));
                    resultado.push('\n');
                }
            }
        } else if !es_include {
            resultado.push_str(linea);
            resultado.push('\n');
        }
    }
    resultado
}

/// Contenido de `~/.ssh/config` con sus `Include` resueltos; vacío si no existe.
pub fn config_del_equipo() -> String {
    std::env::home_dir()
        .map(|inicio| inicio.join(".ssh"))
        .map(|base| texto_con_includes(&base.join("config"), &base, 0))
        .unwrap_or_default()
}

/// Hosts del archivo `~/.ssh/config` de este equipo, incluidos los de sus `Include`.
pub fn hosts_del_equipo() -> Vec<String> {
    hosts_de_texto(&config_del_equipo())
}

/// Opciones de `ssh` que llevan un valor.
const CON_VALOR: &str = "BbcDEeFIiJLlmOoPpQRSWw";

/// Máquina y puerto a los que se conectaría `ssh` con estos argumentos, resolviendo el alias con
/// `HostName` y `Port` del archivo de configuración. `None` si no se encuentra un destino.
pub fn destino_de_argumentos(argumentos: &[String], config: &str) -> Option<(String, u16)> {
    let mut puerto: Option<u16> = None;
    let mut destino: Option<&str> = None;
    let mut i = 0;
    while let Some(a) = argumentos.get(i) {
        i += 1;
        let Some(letras) = a.strip_prefix('-').filter(|l| !l.is_empty()) else {
            // Tras el destino puede haber más opciones; el siguiente argumento suelto ya es la
            // orden que se ejecuta en el servidor.
            if destino.is_some() {
                break;
            }
            destino = Some(a);
            continue;
        };
        // Las opciones se pueden juntar (`-tp 2200`); la que lleva valor cierra el grupo.
        if let Some((k, letra)) = letras.char_indices().find(|(_, c)| CON_VALOR.contains(*c)) {
            let pegado = &letras[k + 1..];
            let valor = if pegado.is_empty() {
                i += 1;
                argumentos.get(i - 1).map(String::as_str)
            } else {
                Some(pegado)
            };
            if letra == 'p' {
                puerto = valor.and_then(|v| v.parse().ok());
            }
        }
    }
    let destino = destino?;
    let alias = destino.rsplit('@').next().unwrap_or(destino);
    let (mut maquina, mut puerto_config) = (alias.to_owned(), None);
    let mut en_bloque = false;
    for linea in config.lines() {
        let linea = linea.split('#').next().unwrap_or("").trim();
        let mut partes = linea.splitn(2, |c: char| c.is_whitespace() || c == '=');
        let clave = partes.next().unwrap_or("").to_ascii_lowercase();
        let valor = partes
            .next()
            .unwrap_or("")
            .trim_start_matches(['=', ' ', '\t'])
            .trim();
        match clave.as_str() {
            "host" => en_bloque = valor.split_whitespace().any(|h| h == alias),
            "hostname" if en_bloque => maquina = valor.to_owned(),
            "port" if en_bloque && puerto_config.is_none() => puerto_config = valor.parse().ok(),
            _ => {}
        }
    }
    if maquina.is_empty() {
        return None;
    }
    Some((maquina, puerto.or(puerto_config).unwrap_or(22)))
}

/// Destino de un perfil SSH usando el `~/.ssh/config` del equipo.
pub fn destino_de_perfil(argumentos: &[String]) -> Option<(String, u16)> {
    destino_de_argumentos(argumentos, &config_del_equipo())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lista_los_alias_sin_comodines_ni_repetidos() {
        let texto = "\
# servidores
Host *
    ServerAliveInterval 30
Host web  produccion
    HostName 10.0.0.5
host=db # base de datos
Host web
Host *.interno !malo
Match host x
";
        assert_eq!(hosts_de_texto(texto), ["web", "produccion", "db"]);
    }

    #[test]
    fn resuelve_maquina_y_puerto_del_alias_o_de_los_argumentos() {
        let config =
            "Host web\n    HostName 10.0.0.5\n    Port 2222\nHost db\n    HostName db.interno\n";
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            destino_de_argumentos(&a(&["web"]), config),
            Some(("10.0.0.5".into(), 2222))
        );
        assert_eq!(
            destino_de_argumentos(&a(&["yo@db"]), config),
            Some(("db.interno".into(), 22))
        );
        assert_eq!(
            destino_de_argumentos(&a(&["-p", "2200", "yo@otro.com"]), config),
            Some(("otro.com".into(), 2200))
        );
        assert_eq!(destino_de_argumentos(&a(&["-v"]), config), None);
        // Lo que sigue al destino es la orden remota, y `-E` lleva valor.
        assert_eq!(
            destino_de_argumentos(
                &a(&["-E", "a.log", "-tp", "2200", "web", "tmux", "a"]),
                config
            ),
            Some(("10.0.0.5".into(), 2200))
        );
        assert_eq!(
            destino_de_argumentos(&a(&["web", "-p", "23", "htop"]), config),
            Some(("10.0.0.5".into(), 23))
        );
    }

    #[test]
    fn sigue_los_include_con_comodines_y_evita_ciclos() {
        let base = std::env::temp_dir().join("krust_prueba_include");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("config.d")).unwrap();
        std::fs::write(
            base.join("config"),
            "Include config.d/*.conf\nInclude config\nHost propio\n",
        )
        .unwrap();
        std::fs::write(
            base.join("config.d").join("a.conf"),
            "Host uno\n  HostName 1.2.3.4\n",
        )
        .unwrap();
        std::fs::write(base.join("config.d").join("b.conf"), "Host dos\n").unwrap();
        std::fs::write(base.join("config.d").join("c.txt"), "Host ignorado\n").unwrap();
        let texto = texto_con_includes(&base.join("config"), &base, 0);
        assert_eq!(hosts_de_texto(&texto), ["uno", "dos", "propio"]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn un_alias_que_parece_opcion_se_descarta() {
        assert!(hosts_de_texto("Host -oProxyCommand=calc").is_empty());
    }
}
