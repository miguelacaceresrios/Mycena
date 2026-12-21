//! Configuración en memoria, guardada en `%APPDATA%\Mycena\config.toml` en
//! cada cambio, y paquetes de idiomas instalados.

use std::fs;
use std::sync::{Mutex, MutexGuard, PoisonError};

use mycena_core::lang;
pub use mycena_core::settings::Settings;

use crate::paths;

static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Settings>> {
    SETTINGS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// La configuración actual (se lee del disco la primera vez).
pub fn get() -> Settings {
    lock().get_or_insert_with(load).clone()
}

/// Aplica un cambio y lo guarda.
pub fn update(change: impl FnOnce(&mut Settings)) -> Settings {
    let mut slot = lock();
    let settings = slot.get_or_insert_with(load);
    change(settings);
    save(settings);
    settings.clone()
}

fn load() -> Settings {
    paths::config_dir()
        .and_then(|dir| fs::read_to_string(dir.join("config.toml")).ok())
        .map(|text| Settings::parse(&text))
        .unwrap_or_else(first_run_defaults)
}

/// Primera vez: el sentido según el idioma de Windows. Con Windows en
/// inglés se escribe en inglés y se lee español; si no, al revés.
fn first_run_defaults() -> Settings {
    let mut settings = Settings::default();
    if windows_language() == "en" {
        settings.write_pair = "en-es".into();
        settings.read_pair = "es-en".into();
    }
    settings
}

fn windows_language() -> String {
    let mut buf = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
    // SAFETY: búfer local escribible con su largo exacto.
    let len = unsafe {
        windows_sys::Win32::Globalization::GetUserDefaultLocaleName(
            buf.as_mut_ptr(),
            buf.len() as i32,
        )
    };
    let name = String::from_utf16_lossy(&buf[..(len.max(1) - 1) as usize]);
    lang::locale_language(&name).to_owned()
}

fn save(settings: &Settings) {
    let Some(dir) = paths::config_dir() else {
        return;
    };
    let result = fs::create_dir_all(&dir)
        .and_then(|()| fs::write(dir.join("config.toml"), settings.to_toml()));
    if let Err(err) = result {
        log::warn!("No se pudo guardar config.toml: {err}");
    }
}

/// Pares con paquete instalado en `%LOCALAPPDATA%\Mycena\models`, ordenados.
pub fn installed_pairs() -> Vec<String> {
    let Some(dir) = paths::models_dir() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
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

/// Pasa el modo escribir al siguiente par instalado. Devuelve el nuevo par, o
/// `None` si no hay ninguno instalado.
pub fn cycle_write_pair() -> Option<String> {
    let pairs = installed_pairs();
    if pairs.is_empty() {
        return None;
    }
    let settings = update(|s| {
        let next = pairs
            .iter()
            .position(|p| *p == s.write_pair)
            .map_or(0, |i| (i + 1) % pairs.len());
        s.write_pair = pairs[next].clone();
    });
    Some(settings.write_pair)
}
