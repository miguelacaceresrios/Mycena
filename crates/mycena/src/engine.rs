//! Cliente del motor offline.
//!
//! `mycena-engine.exe` se lanza la primera vez que se traduce y se le habla por
//! sus pipes de stdin/stdout. Si se cerró por inactividad (o se cayó), la
//! siguiente traducción lo vuelve a abrir. Al cerrarse Mycena, Windows cierra
//! esos pipes y el motor termina solo: nunca queda un proceso huérfano.

use std::io::{self, BufReader};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::{fmt, fs};

use mycena_core::ipc::{AUTO_PREFIX, Request, Response};
use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

const ENGINE_EXE: &str = "mycena-engine.exe";

/// El motor en ejecución, si lo hay. Las acciones ya corren de a una, pero el
/// candado deja claro que nunca hay dos conversaciones a la vez por el pipe.
static ENGINE: Mutex<Option<Process>> = Mutex::new(None);

struct Process {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Process {
    fn spawn() -> Result<Self, EngineError> {
        let path = std::env::current_exe()
            .map_err(EngineError::Start)?
            .with_file_name(ENGINE_EXE);
        // Comprobarlo antes da un mensaje claro en vez de un "archivo no encontrado".
        if fs::metadata(&path).is_err() {
            return Err(EngineError::NotInstalled);
        }
        let mut child = Command::new(&path)
            .arg("--serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            // Sin ventana de consola. Prioridad algo baja: si traduce mientras
            // juegas, el que cede CPU es el motor, no el juego.
            .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
            .spawn()
            .map_err(EngineError::Start)?;
        log::info!("Motor iniciado (pid {})", child.id());

        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            // No pasa con Stdio::piped(), pero si pasara no dejamos el proceso suelto.
            let _ = child.kill();
            return Err(EngineError::Start(io::ErrorKind::BrokenPipe.into()));
        };
        Ok(Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
        })
    }

    fn exchange(&mut self, request: &Request) -> io::Result<Response> {
        request.write_to(&mut self.stdin)?;
        Response::read_from(&mut self.stdout)
    }

    fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Traduce `text` con el paquete de idioma `pair` (por ejemplo `es-en`).
pub fn translate(pair: &str, text: &str) -> Result<String, EngineError> {
    match call(pair.to_owned(), text)? {
        Response::Translated(text) | Response::Detected { text, .. } => Ok(text),
        Response::Skipped => Ok(text.to_owned()),
        Response::MissingModel(pair) => Err(EngineError::MissingModel(pair)),
        Response::Failed(message) => Err(EngineError::Failed(message)),
    }
}

/// Resultado de una traducción automática.
pub enum Auto {
    /// Estaba en otro idioma (`from`) y esta es la traducción.
    Translated { from: String, text: String },
    /// Ya estaba en el idioma de destino, o es demasiado ambiguo ("ok", "lol").
    Skipped,
}

/// Detecta el idioma de `text` y lo traduce a `target` (por ejemplo `es`).
pub fn translate_auto(target: &str, text: &str) -> Result<Auto, EngineError> {
    match call(format!("{AUTO_PREFIX}{target}"), text)? {
        Response::Detected { from, text } => Ok(Auto::Translated { from, text }),
        Response::Translated(text) => Ok(Auto::Translated {
            from: String::new(),
            text,
        }),
        Response::Skipped => Ok(Auto::Skipped),
        Response::MissingModel(pair) => Err(EngineError::MissingModel(pair)),
        Response::Failed(message) => Err(EngineError::Failed(message)),
    }
}

fn call(pair: String, text: &str) -> Result<Response, EngineError> {
    let request = Request {
        pair,
        text: text.to_owned(),
    };
    let mut slot = ENGINE.lock().unwrap_or_else(PoisonError::into_inner);

    // Dos intentos: el motor pudo cerrarse por inactividad justo antes de esta
    // petición; en ese caso se abre uno nuevo y se repite una vez.
    let mut attempts = 2;
    loop {
        attempts -= 1;
        let process = match slot.as_mut() {
            Some(process) => process,
            None => slot.insert(Process::spawn()?),
        };
        match process.exchange(&request) {
            Ok(response) => return Ok(response),
            Err(err) => {
                if let Some(dead) = slot.take() {
                    dead.stop();
                }
                if attempts == 0 {
                    return Err(EngineError::Crashed(err));
                }
                log::info!("El motor no respondió ({err}); se reinicia");
            }
        }
    }
}

#[derive(Debug)]
pub enum EngineError {
    NotInstalled,
    Start(io::Error),
    MissingModel(String),
    Failed(String),
    Crashed(io::Error),
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::NotInstalled => write!(
                f,
                "No encontré {ENGINE_EXE} junto a mycena.exe. Vuelve a descomprimir Mycena \
                 en su carpeta."
            ),
            EngineError::Start(err) => write!(f, "No se pudo abrir el motor de traducción: {err}"),
            EngineError::MissingModel(pair) => write!(
                f,
                "Falta el paquete de idioma {pair}. Instálalo en \
                 %LOCALAPPDATA%\\Mycena\\models\\{pair}."
            ),
            EngineError::Failed(message) => write!(f, "El motor de traducción falló: {message}"),
            EngineError::Crashed(err) => {
                write!(f, "El motor de traducción se cerró inesperadamente: {err}")
            }
        }
    }
}
