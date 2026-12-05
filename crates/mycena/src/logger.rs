//! Logger mínimo a archivo para la fachada `log`.
//!
//! Escribe en `%LOCALAPPDATA%\Mycena\mycena.log`. Al arrancar, el log de la
//! sesión anterior pasa a `mycena.old.log`: si la app se cerró por un error y
//! se vuelve a abrir, la evidencia no se pierde. En debug también escribe en la
//! consola.
//!
//! Privacidad: nunca se loguea texto del usuario (lo que se traduce), solo
//! eventos y errores.

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use log::{LevelFilter, Log, Metadata, Record};
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

use crate::paths;

struct FileLogger {
    file: Mutex<Option<File>>,
}

static LOGGER: FileLogger = FileLogger {
    file: Mutex::new(None),
};

/// Ruta del log. `None` si `%LOCALAPPDATA%` no está definida.
pub fn log_path() -> Option<PathBuf> {
    Some(paths::local_dir()?.join("mycena.log"))
}

/// Instala el logger. Si no se puede crear el archivo, los logs se descartan
/// (en debug siguen saliendo por consola): la app no depende de ellos.
pub fn init() {
    let file = log_path().and_then(|path| {
        fs::create_dir_all(path.parent()?).ok()?;
        let _ = fs::rename(&path, path.with_extension("old.log"));
        File::create(path).ok()
    });
    *LOGGER.file.lock().unwrap_or_else(|e| e.into_inner()) = file;

    if log::set_logger(&LOGGER).is_ok() {
        let level = if cfg!(debug_assertions) {
            LevelFilter::Debug
        } else {
            LevelFilter::Info
        };
        log::set_max_level(level);
    }
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!("{} {:<5} {}\n", timestamp(), record.level(), record.args());
        if cfg!(debug_assertions) {
            eprint!("{line}");
        }
        if let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {
        if let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let _ = file.flush();
        }
    }
}

fn timestamp() -> String {
    let mut t = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    // SAFETY: GetLocalTime solo escribe en la estructura que le pasamos, que es
    // válida y exclusiva durante la llamada.
    unsafe { GetLocalTime(&mut t) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}
