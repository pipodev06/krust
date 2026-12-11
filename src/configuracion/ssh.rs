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

/// Hosts del archivo `~/.ssh/config` de este equipo; vacío si no existe.
pub fn hosts_del_equipo() -> Vec<String> {
    std::env::home_dir()
        .map(|inicio| inicio.join(".ssh").join("config"))
        .and_then(|ruta| std::fs::read_to_string(ruta).ok())
        .map(|texto| hosts_de_texto(&texto))
        .unwrap_or_default()
}

/// Máquina y puerto a los que se conectaría `ssh` con estos argumentos, resolviendo el alias con
/// `HostName` y `Port` del archivo de configuración. `None` si no se encuentra un destino.
pub fn destino_de_argumentos(argumentos: &[String], config: &str) -> Option<(String, u16)> {
    let mut puerto: Option<u16> = None;
    let mut destino: Option<&str> = None;
    let mut i = 0;
    while i < argumentos.len() {
        let a = argumentos[i].as_str();
        if a == "-p" {
            puerto = argumentos.get(i + 1).and_then(|p| p.parse().ok());
            i += 2;
        } else if let Some(p) = a.strip_prefix("-p") {
            puerto = p.parse().ok();
            i += 1;
        } else if matches!(
            a,
            "-i" | "-o" | "-l" | "-J" | "-F" | "-L" | "-R" | "-D" | "-b"
        ) {
            i += 2;
        } else if a.starts_with('-') {
            i += 1;
        } else {
            destino = Some(a);
            i += 1;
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
    let config = std::env::home_dir()
        .map(|inicio| inicio.join(".ssh").join("config"))
        .and_then(|ruta| std::fs::read_to_string(ruta).ok())
        .unwrap_or_default();
    destino_de_argumentos(argumentos, &config)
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
    }

    #[test]
    fn un_alias_que_parece_opcion_se_descarta() {
        assert!(hosts_de_texto("Host -oProxyCommand=calc").is_empty());
    }
}
