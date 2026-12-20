//! Pares de idiomas y troceo del texto antes de pasarlo al modelo.

/// Un par válido es `origen-destino` con códigos ISO de 2 o 3 letras
/// minúsculas, como `es-en` o `spa-eng`. El motor lo usa como nombre de
/// carpeta, así que esta validación también impide rutas como `..\..\algo`.
pub fn is_valid_pair(pair: &str) -> bool {
    let Some((from, to)) = pair.split_once('-') else {
        return false;
    };
    let code = |c: &str| (2..=3).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_lowercase());
    code(from) && code(to) && from != to
}

/// Nombre en español de un código de idioma; el código mismo si no se conoce.
pub fn language_name(code: &str) -> &str {
    match code {
        "es" | "spa" => "Español",
        "en" | "eng" => "Inglés",
        "pt" | "por" => "Portugués",
        "fr" | "fra" => "Francés",
        "de" | "deu" => "Alemán",
        "it" | "ita" => "Italiano",
        "nl" | "nld" => "Neerlandés",
        "ru" | "rus" => "Ruso",
        "uk" | "ukr" => "Ucraniano",
        "pl" | "pol" => "Polaco",
        "tr" | "tur" => "Turco",
        "ar" | "ara" => "Árabe",
        "zh" | "zho" => "Chino",
        "ja" | "jpn" => "Japonés",
        "ko" | "kor" => "Coreano",
        other => other,
    }
}

/// `es-en` → `Español → Inglés`, para menús y avisos.
pub fn pair_label(pair: &str) -> String {
    match pair.split_once('-') {
        Some((from, to)) => format!("{} → {}", language_name(from), language_name(to)),
        None => pair.to_owned(),
    }
}

/// Elige el par instalado para traducir a `target`, opcionalmente desde `from`.
/// Sin `from` y con varios orígenes posibles, prefiere el inglés, que es lo
/// más común en chats; si no, el primero.
pub fn choose_pair<'a>(
    installed: &'a [String],
    from: Option<&str>,
    target: &str,
) -> Option<&'a str> {
    let candidates: Vec<&String> = installed
        .iter()
        .filter(|pair| {
            pair.split_once('-')
                .is_some_and(|(f, t)| t == target && from.is_none_or(|from| from == f))
        })
        .collect();
    candidates
        .iter()
        .find(|pair| pair.starts_with("en-"))
        .or(candidates.first())
        .map(|pair| pair.as_str())
}

/// Idioma de un locale de Discord o del sistema: `es-ES` → `es`, `pt-BR` → `pt`.
pub fn locale_language(locale: &str) -> &str {
    locale.split(['-', '_']).next().unwrap_or(locale)
}

/// Traduce `text` línea por línea con una sola llamada a `translate`.
///
/// Los modelos traducen mejor frases sueltas que bloques con saltos de línea, y
/// así se conservan intactos los saltos (`\n` o `\r\n`), las líneas vacías y
/// la sangría de cada línea. `translate` recibe solo las líneas con contenido,
/// ya recortadas, y debe devolver una traducción por cada una.
pub fn translate_lines<E>(
    text: &str,
    translate: impl FnOnce(&[&str]) -> Result<Vec<String>, E>,
) -> Result<String, E> {
    // (espacio inicial, contenido, espacio final con un posible '\r')
    let parts: Vec<(&str, &str, &str)> = text
        .split('\n')
        .map(|line| {
            let content = line.trim();
            let start = line.len() - line.trim_start().len();
            (&line[..start], content, &line[start + content.len()..])
        })
        .collect();
    let batch: Vec<&str> = parts
        .iter()
        .map(|p| p.1)
        .filter(|c| !c.is_empty())
        .collect();
    if batch.is_empty() {
        return Ok(text.to_owned());
    }

    let mut translated = translate(&batch)?.into_iter();
    let mut out = String::with_capacity(text.len() * 2);
    for (i, (before, content, after)) in parts.into_iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(before);
        if !content.is_empty() {
            // Si el traductor devolviera de menos, mejor el original que perder la línea.
            match translated.next() {
                Some(line) => out.push_str(&line),
                None => out.push_str(content),
            }
        }
        out.push_str(after);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upper(batch: &[&str]) -> Result<Vec<String>, ()> {
        Ok(batch.iter().map(|s| s.to_uppercase()).collect())
    }

    #[test]
    fn pares_validos_e_invalidos() {
        for ok in ["es-en", "en-es", "spa-eng", "pt-br"] {
            assert!(is_valid_pair(ok), "{ok}");
        }
        for bad in [
            "", "es", "es-", "-en", "es-es", "ES-en", "es_en", "..-en", "es-en-fr", "e-en",
        ] {
            assert!(!is_valid_pair(bad), "{bad}");
        }
    }

    #[test]
    fn elige_par_por_destino_y_origen() {
        let installed: Vec<String> = ["en-es", "es-en", "fr-es", "pt-es"]
            .map(String::from)
            .to_vec();
        assert_eq!(choose_pair(&installed, None, "en"), Some("es-en"));
        // Varios orígenes hacia español: sin `from`, el inglés.
        assert_eq!(choose_pair(&installed, None, "es"), Some("en-es"));
        assert_eq!(choose_pair(&installed, Some("fr"), "es"), Some("fr-es"));
        assert_eq!(choose_pair(&installed, Some("de"), "es"), None);
        assert_eq!(choose_pair(&installed, None, "ru"), None);
    }

    #[test]
    fn idioma_del_locale() {
        assert_eq!(locale_language("es-ES"), "es");
        assert_eq!(locale_language("pt_BR"), "pt");
        assert_eq!(locale_language("en"), "en");
    }

    #[test]
    fn conserva_saltos_sangria_y_lineas_vacias() {
        let text = "  hola\r\n\r\nqué tal  \n\tchau";
        assert_eq!(
            translate_lines(text, upper).unwrap(),
            "  HOLA\r\n\r\nQUÉ TAL  \n\tCHAU"
        );
    }

    #[test]
    fn una_sola_llamada_con_lineas_recortadas() {
        let mut calls = 0;
        let out = translate_lines(" a \n\n b", |batch| {
            calls += 1;
            assert_eq!(batch, ["a", "b"]);
            Ok::<_, ()>(vec!["x".into(), "y".into()])
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(out, " x \n\n y");
    }

    #[test]
    fn solo_espacios_no_llama_al_traductor() {
        let out = translate_lines(" \r\n ", |_| -> Result<Vec<String>, ()> {
            panic!("no debería traducir")
        });
        assert_eq!(out.unwrap(), " \r\n ");
    }

    #[test]
    fn si_faltan_traducciones_deja_el_original() {
        let out = translate_lines("a\nb", |_| Ok::<_, ()>(vec!["x".into()])).unwrap();
        assert_eq!(out, "x\nb");
    }
}
