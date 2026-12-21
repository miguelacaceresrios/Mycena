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

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{env, thread};

use mycena_core::ipc::{AUTO_PREFIX, Request, Response};
use mycena_core::lang;
use mycena_engine::Engine;

/// Tiempo sin peticiones tras el cual el motor se cierra. Cubre una charla con
/// pausas; volver a abrirlo cuesta ~0,5 s por modelo.
const IDLE_EXIT: Duration = Duration::from_secs(3 * 60);

/// Cada cuánto mira el vigilante si pasó [`IDLE_EXIT`].
const IDLE_CHECK: Duration = Duration::from_secs(10);

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--serve") => serve(),
        Some(pair) if lang::is_valid_pair(pair) || pair.starts_with(AUTO_PREFIX) => {
            cli(pair, &args[1..])
        }
        _ => {
            eprintln!("uso: mycena-engine --serve");
            eprintln!("     mycena-engine <par> \"frase\" ...   (ejemplo: es-en, o auto-es)");
            ExitCode::from(2)
        }
    }
}

/// Modo servidor: atiende peticiones hasta que se cierre el pipe o pase
/// [`IDLE_EXIT`] sin uso.
fn serve() -> ExitCode {
    let Some(mut engine) = models_dir().map(Engine::new) else {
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
        let response = match request.pair.strip_prefix(AUTO_PREFIX) {
            Some(target) => engine.translate_auto(target, &request.text),
            None => engine.translate(&request.pair, &request.text),
        };
        if let Err(err) = response.write_to(&mut output) {
            eprintln!("no se pudo responder: {err}");
            return ExitCode::FAILURE;
        }
        *idle() = Some(Instant::now());
    }
}

/// Modo prueba: traduce las frases de la línea de comandos y mide tiempos.
fn cli(pair: &str, sentences: &[String]) -> ExitCode {
    let Some(mut engine) = models_dir().map(Engine::new) else {
        eprintln!("no se encontró %LOCALAPPDATA%");
        return ExitCode::FAILURE;
    };
    for sentence in sentences {
        let start = Instant::now();
        let response = match pair.strip_prefix(AUTO_PREFIX) {
            Some(target) => engine.translate_auto(target, sentence),
            None => engine.translate(pair, sentence),
        };
        let ms = start.elapsed().as_millis();
        match response {
            Response::Translated(text) => println!("{sentence}\n  → {text}  ({ms} ms)"),
            Response::Detected { from, text } => {
                println!("{sentence}\n  → [{from}] {text}  ({ms} ms)");
            }
            Response::Skipped => println!("{sentence}\n  → (sin traducir: mismo idioma o ambiguo)"),
            Response::MissingModel(pair) => {
                eprintln!(
                    "falta el modelo {pair} en {}",
                    engine.models_dir().display()
                );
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

/// `%LOCALAPPDATA%\\Mycena\\models`, con una carpeta por par (`es-en`, ...).
fn models_dir() -> Option<PathBuf> {
    Some(
        PathBuf::from(env::var_os("LOCALAPPDATA")?)
            .join("Mycena")
            .join("models"),
    )
}
