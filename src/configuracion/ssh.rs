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
    fn un_alias_que_parece_opcion_se_descarta() {
        assert!(hosts_de_texto("Host -oProxyCommand=calc").is_empty());
    }
}
