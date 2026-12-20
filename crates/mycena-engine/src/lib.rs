//! Motor de traducción offline: CTranslate2 + modelos OPUS-MT en int8.
//!
//! Lo usan `mycena-engine.exe` (para la app de bandeja) y `mycena-bot`.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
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
