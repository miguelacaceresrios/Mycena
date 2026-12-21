//! Motor de traducción offline: CTranslate2 + modelos OPUS-MT en int8.
//!
//! Lo usan `mycena-engine.exe` (para la app de bandeja) y `mycena-bot`.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread;

use ct2rs::tokenizers::sentencepiece::Tokenizer;
use ct2rs::{ComputeType, Config, TranslationOptions, Translator};
use mycena_core::ipc::Response;
use mycena_core::lang;

/// Hilos por traducción. Las frases de chat son cortas: más hilos apenas
/// ayudan y le quitarían CPU al juego o a la app de chat.
const MAX_THREADS: usize = 4;

pub struct Engine {
    /// Carpeta con un paquete de idioma por par (`es-en`, ...).
    models_dir: PathBuf,
    /// Modelos ya cargados: el primer uso de cada par paga la carga (~0,5 s).
    loaded: HashMap<String, Translator<Tokenizer>>,
    options: TranslationOptions<String, String>,
}

impl Engine {
    pub fn new(models_dir: PathBuf) -> Self {
        let options = TranslationOptions {
            // 2 da casi la misma calidad que el 4 por defecto, más rápido.
            beam_size: 2,
            ..TranslationOptions::default()
        };
        Self {
            models_dir,
            loaded: HashMap::new(),
            options,
        }
    }

    pub fn models_dir(&self) -> &Path {
        &self.models_dir
    }

    /// Pares con paquete instalado, ordenados.
    pub fn installed_pairs(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.models_dir) else {
            return Vec::new();
        };
        let mut pairs: Vec<String> = entries
            .flatten()
            .filter(|entry| entry.path().join("model.bin").is_file())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| lang::is_valid_pair(name))
            .collect();
        pairs.sort();
        pairs
    }

    /// Traduce `text` con el paquete `pair`, cargándolo la primera vez.
    pub fn translate(&mut self, pair: &str, text: &str) -> Response {
        if !lang::is_valid_pair(pair) {
            return Response::Failed(format!("par de idiomas no válido: {pair:?}"));
        }
        match self.load(pair) {
            Ok(true) => {}
            Ok(false) => return Response::MissingModel(pair.to_owned()),
            Err(err) => return Response::Failed(format!("no se pudo cargar {pair}: {err}")),
        }
        let Some(translator) = self.loaded.get(pair) else {
            return Response::MissingModel(pair.to_owned());
        };
        let options = &self.options;
        let result = lang::translate_lines(text, |batch| {
            translator
                .translate_batch(batch, options, None)
                .map(|out| out.into_iter().map(|(text, _score)| text).collect())
        });
        match result {
            Ok(translated) => Response::Translated(translated),
            Err(err) => Response::Failed(format!("falló la traducción {pair}: {err}")),
        }
    }

    /// Detecta el idioma de `text` y lo traduce a `target`. Si no hay paquete
    /// directo, pasa por el inglés (por ejemplo `pt-en` + `en-es`).
    pub fn translate_auto(&mut self, target: &str, text: &str) -> Response {
        if !(2..=3).contains(&target.len()) || !target.bytes().all(|b| b.is_ascii_lowercase()) {
            return Response::Failed(format!("idioma de destino no válido: {target:?}"));
        }
        let Some(from) = detect(text) else {
            return Response::Skipped;
        };
        if from == target {
            return Response::Skipped;
        }
        let detected = |response: Response| match response {
            Response::Translated(text) => Response::Detected {
                from: from.to_owned(),
                text,
            },
            other => other,
        };

        let installed = self.installed_pairs();
        let direct = format!("{from}-{target}");
        if installed.contains(&direct) {
            return detected(self.translate(&direct, text));
        }
        let (to_english, from_english) = (format!("{from}-en"), format!("en-{target}"));
        if from != "en"
            && target != "en"
            && installed.contains(&to_english)
            && installed.contains(&from_english)
        {
            let english = match self.translate(&to_english, text) {
                Response::Translated(english) => english,
                other => return other,
            };
            return detected(self.translate(&from_english, &english));
        }
        Response::MissingModel(direct)
    }

    /// Carga el modelo del par si aún no lo está. `Ok(false)` si el paquete de
    /// idioma no está instalado.
    fn load(&mut self, pair: &str) -> Result<bool, BoxError> {
        if !self.loaded.contains_key(pair) {
            let dir = self.models_dir.join(pair);
            if !dir.join("model.bin").is_file() {
                return Ok(false);
            }
            let threads = thread::available_parallelism().map_or(1, |n| n.get());
            let config = Config {
                // Los pesos ya vienen en int8: así no se expanden a float32 en RAM.
                compute_type: ComputeType::INT8,
                num_threads_per_replica: threads.min(MAX_THREADS),
                ..Config::default()
            };
            let translator = Translator::with_tokenizer(&dir, Tokenizer::new(&dir)?, &config)?;
            self.loaded.insert(pair.to_owned(), translator);
        }
        Ok(true)
    }
}

/// `ct2rs` devuelve `anyhow::Error`; se convierte a esto para no agregar
/// `anyhow` como dependencia directa. Solo se usa su `Display`.
type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Idiomas que el motor sabe reconocer (los de las features de `lingua`).
const DETECTABLE: [(lingua::Language, &str); 7] = [
    (lingua::Language::Spanish, "es"),
    (lingua::Language::English, "en"),
    (lingua::Language::Portuguese, "pt"),
    (lingua::Language::French, "fr"),
    (lingua::Language::German, "de"),
    (lingua::Language::Italian, "it"),
    (lingua::Language::Russian, "ru"),
];

/// Confianza mínima (0–1) para aceptar una detección: por debajo, el mensaje es
/// demasiado corto o ambiguo ("ok", "lol") y es mejor no traducirlo.
const MIN_CONFIDENCE: f64 = 0.6;

/// Detecta el idioma de `text` y devuelve su código ISO 639-1, o `None` si no
/// hay suficiente certeza.
pub fn detect(text: &str) -> Option<&'static str> {
    detect_with_confidence(text).and_then(|(code, c)| (c >= MIN_CONFIDENCE).then_some(code))
}

/// Como [`detect`], pero con la confianza, para calibrar.
pub fn detect_with_confidence(text: &str) -> Option<(&'static str, f64)> {
    static DETECTOR: OnceLock<lingua::LanguageDetector> = OnceLock::new();
    let detector = DETECTOR.get_or_init(|| {
        lingua::LanguageDetectorBuilder::from_languages(&DETECTABLE.map(|(l, _)| l)).build()
    });
    let (language, confidence) = detector
        .compute_language_confidence_values(text)
        .into_iter()
        .next()?;
    let code = DETECTABLE.iter().find(|(l, _)| *l == language)?.1;
    Some((code, confidence))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detecta_frases_de_chat() {
        assert_eq!(
            detect("Hola, ¿vienes a la reunión de mañana a las diez?"),
            Some("es")
        );
        assert_eq!(
            detect("Hey, are you joining the meeting tomorrow at ten?"),
            Some("en")
        );
        assert_eq!(
            detect("Olá, você vem para a reunião amanhã às dez?"),
            Some("pt")
        );
        assert_eq!(detect("gg ez, see you tomorrow?"), Some("en"));
        assert_eq!(detect("jajaja"), Some("es"));
    }

    #[test]
    fn no_adivina_lo_ambiguo() {
        for text in ["ok", "lol", "nos vemos", "", "👍"] {
            assert_eq!(detect(text), None, "{text:?}");
        }
    }
}
