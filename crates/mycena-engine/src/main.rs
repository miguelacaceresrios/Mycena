//! Motor de traducción offline (CTranslate2 + modelos OPUS-MT en int8).
//!
//! Lo lanza `mycena.exe` bajo demanda con `--serve` y le habla por stdin/stdout
//! con el protocolo de `mycena_core::ipc`. Se cierra solo cuando:
//! - `mycena.exe` cierra el pipe (o muere: Windows lo cierra por él), o
//! - pasa [`IDLE_EXIT`] sin peticiones, para devolver la RAM de los modelos.
//!
//! Para probar un paquete de idioma a mano:
//!
//! ```text
//! mycena-engine es-en "hola, ¿cómo estás?" "otra frase"
//! ```

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{env, thread};

use ct2rs::tokenizers::sentencepiece::Tokenizer;
use ct2rs::{ComputeType, Config, TranslationOptions, Translator};
use mycena_core::ipc::{Request, Response};
use mycena_core::lang;

/// Tiempo sin peticiones tras el cual el motor se cierra. Cubre una charla con
/// pausas; volver a abrirlo cuesta ~0,5 s por modelo.
const IDLE_EXIT: Duration = Duration::from_secs(3 * 60);

/// Cada cuánto mira el vigilante si pasó [`IDLE_EXIT`].
const IDLE_CHECK: Duration = Duration::from_secs(10);

/// Hilos por traducción. Las frases de chat son cortas: más hilos apenas
/// ayudan y le quitarían CPU al juego o a la app de chat.
const MAX_THREADS: usize = 4;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--serve") => serve(),
        Some(pair) if lang::is_valid_pair(pair) => cli(pair, &args[1..]),
        _ => {
            eprintln!("uso: mycena-engine --serve");
            eprintln!("     mycena-engine <par> \"frase\" ...   (ejemplo: es-en)");
            ExitCode::from(2)
        }
    }
}

/// Modo servidor: atiende peticiones hasta que se cierre el pipe o pase
/// [`IDLE_EXIT`] sin uso.
fn serve() -> ExitCode {
    let Some(mut engine) = Engine::new() else {
        eprintln!("no se encontró %LOCALAPPDATA%");
        return ExitCode::FAILURE;
    };

    // `Some(desde)`: esperando una petición desde ese momento.
    // `None`: atendiendo una; el vigilante no debe cerrar a mitad.
    static IDLE_SINCE: Mutex<Option<Instant>> = Mutex::new(None);
    let idle = || IDLE_SINCE.lock().unwrap_or_else(PoisonError::into_inner);
    *idle() = Some(Instant::now());

    thread::spawn(move || {
        loop {
            thread::sleep(IDLE_CHECK);
            // Se sale con el candado tomado: así el hilo principal no puede
            // empezar una petición entre la comprobación y la salida.
            let since = idle();
            if since.is_some_and(|t| t.elapsed() >= IDLE_EXIT) {
                std::process::exit(0);
            }
        }
    });

    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    loop {
        let request = match Request::read_from(&mut input) {
            Ok(Some(request)) => request,
            Ok(None) => return ExitCode::SUCCESS, // mycena.exe cerró el pipe
            Err(err) => {
                eprintln!("petición inválida: {err}");
                return ExitCode::FAILURE;
            }
        };
        *idle() = None;
        let response = engine.translate(&request.pair, &request.text);
        if let Err(err) = response.write_to(&mut output) {
            eprintln!("no se pudo responder: {err}");
            return ExitCode::FAILURE;
        }
        *idle() = Some(Instant::now());
    }
}

/// Modo prueba: traduce las frases de la línea de comandos y mide tiempos.
fn cli(pair: &str, sentences: &[String]) -> ExitCode {
    let Some(mut engine) = Engine::new() else {
        eprintln!("no se encontró %LOCALAPPDATA%");
        return ExitCode::FAILURE;
    };
    for sentence in sentences {
        let start = Instant::now();
        let response = engine.translate(pair, sentence);
        let ms = start.elapsed().as_millis();
        match response {
            Response::Translated(text) => println!("{sentence}\n  → {text}  ({ms} ms)"),
            Response::MissingModel(pair) => {
                eprintln!("falta el modelo {pair} en {}", engine.models_dir.display());
                return ExitCode::FAILURE;
            }
            Response::Failed(message) => {
                eprintln!("error: {message}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

struct Engine {
    /// `%LOCALAPPDATA%\Mycena\models`, con una carpeta por par (`es-en`, ...).
    models_dir: PathBuf,
    /// Modelos ya cargados: el primer uso de cada par paga la carga (~0,5 s).
    loaded: HashMap<String, Translator<Tokenizer>>,
    options: TranslationOptions<String, String>,
}

impl Engine {
    fn new() -> Option<Self> {
        let models_dir = PathBuf::from(env::var_os("LOCALAPPDATA")?)
            .join("Mycena")
            .join("models");
        let options = TranslationOptions {
            // 2 da casi la misma calidad que el 4 por defecto, más rápido.
            beam_size: 2,
            ..TranslationOptions::default()
        };
        Some(Self {
            models_dir,
            loaded: HashMap::new(),
            options,
        })
    }

    fn translate(&mut self, pair: &str, text: &str) -> Response {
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
