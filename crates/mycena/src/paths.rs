//! Carpetas de Mycena. Todo lo que la app escribe en disco vive en dos lugares,
//! así que desinstalar es borrar la carpeta del exe y estas dos.

use std::path::PathBuf;

/// `%APPDATA%\Mycena`: configuración del usuario (`config.toml`, `frases.toml`).
pub fn config_dir() -> Option<PathBuf> {
    known_dir("APPDATA")
}

/// `%LOCALAPPDATA%\Mycena`: datos de esta PC (log, paquetes de idiomas).
pub fn local_dir() -> Option<PathBuf> {
    known_dir("LOCALAPPDATA")
}

/// `%LOCALAPPDATA%\Mycena\models`: un paquete de idioma por carpeta (`es-en`...).
pub fn models_dir() -> Option<PathBuf> {
    Some(local_dir()?.join("models"))
}

fn known_dir(var: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os(var)?).join("Mycena"))
}
