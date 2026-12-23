//! Diferencias entre dos textos, línea por línea, con la forma que les da `git diff`.

/// Líneas iguales que se muestran alrededor de cada cambio.
const CONTEXTO: usize = 3;

/// Por encima de esto no se busca la mejor correspondencia: lo del medio sale quitado y agregado.
const MAX_CASILLAS: usize = 4_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Paso {
    Igual,
    Quitada,
    Agregada,
}

/// Cómo se pasa de unas líneas a otras.
fn pasos(viejas: &[&str], nuevas: &[&str]) -> Vec<Paso> {
    let iguales = viejas
        .iter()
        .zip(nuevas)
        .take_while(|(a, b)| a == b)
        .count();
    let (v, n) = (&viejas[iguales..], &nuevas[iguales..]);
    let finales = v
        .iter()
        .rev()
        .zip(n.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (v, n) = (&v[..v.len() - finales], &n[..n.len() - finales]);
    let mut pasos = vec![Paso::Igual; iguales];
    let ancho = n.len() + 1;
    if v.len().saturating_mul(ancho) > MAX_CASILLAS {
        pasos.extend(std::iter::repeat_n(Paso::Quitada, v.len()));
        pasos.extend(std::iter::repeat_n(Paso::Agregada, n.len()));
    } else {
        // `largo[i * ancho + j]`: líneas en común, en orden, entre `v[i..]` y `n[j..]`.
        let mut largo = vec![0u32; (v.len() + 1) * ancho];
        for i in (0..v.len()).rev() {
            for j in (0..n.len()).rev() {
                largo[i * ancho + j] = if v[i] == n[j] {
                    largo[(i + 1) * ancho + j + 1] + 1
                } else {
                    largo[(i + 1) * ancho + j].max(largo[i * ancho + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < v.len() || j < n.len() {
            if i < v.len() && j < n.len() && v[i] == n[j] {
                pasos.push(Paso::Igual);
                (i, j) = (i + 1, j + 1);
            } else if j == n.len()
                || (i < v.len() && largo[(i + 1) * ancho + j] >= largo[i * ancho + j + 1])
            {
                pasos.push(Paso::Quitada);
                i += 1;
            } else {
                pasos.push(Paso::Agregada);
                j += 1;
            }
        }
    }
    pasos.extend(std::iter::repeat_n(Paso::Igual, finales));
    pasos
}

fn en_lineas(texto: &str) -> Vec<&str> {
    texto.lines().collect()
}

/// Cuántas líneas se agregaron y cuántas se quitaron.
pub fn contar(viejo: &str, nuevo: &str) -> (u32, u32) {
    let pasos = pasos(&en_lineas(viejo), &en_lineas(nuevo));
    let cuantos = |cual| pasos.iter().filter(|p| **p == cual).count() as u32;
    (cuantos(Paso::Agregada), cuantos(Paso::Quitada))
}

/// Los cambios con sus líneas de alrededor. Cada tramo empieza con `@@ -línea +línea @@`.
pub fn diferencias(viejo: &str, nuevo: &str) -> Vec<String> {
    let (viejas, nuevas) = (en_lineas(viejo), en_lineas(nuevo));
    let pasos = pasos(&viejas, &nuevas);
    let mut cerca = vec![false; pasos.len()];
    for (n, paso) in pasos.iter().enumerate() {
        if *paso != Paso::Igual {
            let hasta = (n + CONTEXTO + 1).min(pasos.len());
            cerca[n.saturating_sub(CONTEXTO)..hasta].fill(true);
        }
    }
    let (mut i, mut j, mut dentro) = (0, 0, false);
    let mut salida = Vec::new();
    for (paso, cerca) in pasos.into_iter().zip(cerca) {
        if cerca && !dentro {
            salida.push(format!("@@ -{} +{} @@", i + 1, j + 1));
        }
        dentro = cerca;
        let (signo, linea) = match paso {
            Paso::Agregada => ('+', nuevas[j]),
            Paso::Quitada => ('-', viejas[i]),
            Paso::Igual => (' ', viejas[i]),
        };
        if cerca {
            salida.push(format!("{signo}{linea}"));
        }
        i += usize::from(paso != Paso::Agregada);
        j += usize::from(paso != Paso::Quitada);
    }
    salida
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn muestra_solo_lo_que_cambia_con_su_contexto() {
        let viejo = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
        let nuevo = "1\n2\n3\n4\ncinco\n6\n7\n8\n9\ndiez\n";
        assert_eq!(contar(viejo, nuevo), (2, 1));
        let esperado = [
            "@@ -2 +2 @@",
            " 2",
            " 3",
            " 4",
            "-5",
            "+cinco",
            " 6",
            " 7",
            " 8",
            " 9",
            "+diez",
        ];
        assert_eq!(diferencias(viejo, nuevo), esperado);
        assert_eq!(contar("a\nb\n", ""), (0, 2));
        assert!(diferencias("igual\n", "igual\n").is_empty());
    }
}
