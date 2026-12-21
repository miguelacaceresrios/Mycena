//! Lo que hacen los atajos: escribir, leer y deshacer.
//!
//! Cada acción corre en un hilo worker propio porque espera teclas y al
//! portapapeles de otras apps; el loop de mensajes sigue libre mientras tanto.
//! Regla de oro: toda salida, buena o mala, deja el portapapeles del usuario
//! como estaba. Nunca se loguea su texto, solo el largo.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{fmt, io, thread};

use mycena_core::lang::pair_label;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_A, VK_C, VK_RETURN, VK_RIGHT, VK_V};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, PostMessageW, SetForegroundWindow, WM_CLOSE,
};

use crate::clipboard::{self, Clipboard, Snapshot};
use crate::engine::{self, Auto, EngineError};
use crate::hotkeys::Hotkey;
use crate::input;
use crate::settings;
use crate::tray::{self, Notice};

/// Largo máximo aceptado. Discord permite 2000 caracteres (4000 con Nitro):
/// algo más largo casi seguro significa que Ctrl+A seleccionó otra cosa, como
/// una página o un documento entero.
const MAX_CHARS: usize = 4000;

/// Cuánto esperar a que una app procese Ctrl+C (Electron puede tardar ~100 ms).
const COPY_TIMEOUT: Duration = Duration::from_millis(600);

/// Margen para que la app lea el portapapeles tras Ctrl+V antes de restaurar
/// el contenido original: Windows no avisa cuándo terminó de leerlo.
const PASTE_SETTLE: Duration = Duration::from_millis(400);

const KEY_RELEASE_TIMEOUT: Duration = Duration::from_secs(3);

static BUSY: AtomicBool = AtomicBool::new(false);

/// Se pidió salir mientras corría una acción: se sale al terminarla.
static EXIT_PENDING: AtomicBool = AtomicBool::new(false);

/// Texto original del último modo escribir y la ventana donde se escribió,
/// para deshacer. Solo vive en memoria.
static LAST_WRITE: Mutex<Option<(usize, String)>> = Mutex::new(None);

/// HWND que se puede mover a un hilo worker.
#[derive(Clone, Copy)]
pub struct Window(pub HWND);

// SAFETY: un HWND es un identificador del sistema, no memoria del proceso: es
// válido desde cualquier hilo. Aquí solo se usa como dueño del portapapeles,
// para Shell_NotifyIcon y para PostMessageW, que no exigen el hilo que creó la
// ventana.
unsafe impl Send for Window {}

impl Window {
    fn hwnd(self) -> HWND {
        self.0
    }

    fn close(self) {
        // SAFETY: PostMessageW solo encola el mensaje; si la ventana ya no
        // existe, falla sin efectos.
        unsafe { PostMessageW(self.hwnd(), WM_CLOSE, 0, 0) };
    }
}

/// Lanza la acción del atajo en un hilo worker. Si ya hay una en curso, se ignora.
pub fn run(window: Window, hotkey: Hotkey) {
    if hotkey == Hotkey::CycleLanguage {
        // Rápido y sin esperar teclas: se atiende en el hilo principal.
        let (kind, text) = match settings::cycle_write_pair() {
            Some(pair) => (
                Notice::Info,
                format!("Lo que escribes: {}", pair_label(&pair)),
            ),
            None => (
                Notice::Warning,
                "No hay paquetes de idiomas instalados.".to_owned(),
            ),
        };
        tray::refresh_tip(window.hwnd(), false);
        tray::notify(window.hwnd(), kind, "Mycena", &text);
        return;
    }
    if EXIT_PENDING.load(Ordering::SeqCst) || BUSY.swap(true, Ordering::SeqCst) {
        log::debug!("{} ignorado: hay otra acción en curso", hotkey.label());
        return;
    }
    let spawned = thread::Builder::new()
        .name("mycena-accion".into())
        .spawn(move || {
            let _busy = BusyGuard(window);
            let result = match hotkey {
                Hotkey::Write => write(window),
                Hotkey::Read => read(window),
                Hotkey::Undo => undo(window),
                Hotkey::CycleLanguage => Ok(()), // se atiende arriba, sin hilo
            };
            if let Err(failure) = result {
                log::warn!("{}: {failure}", hotkey.label());
                tray::notify(
                    window.hwnd(),
                    Notice::Warning,
                    "Mycena",
                    &failure.to_string(),
                );
            }
        });
    if let Err(err) = spawned {
        BUSY.store(false, Ordering::SeqCst);
        log::error!("No se pudo crear el hilo de la acción: {err}");
    }
}

/// Cierra la app, pero sin cortar una acción a la mitad: matar el hilo antes
/// de restaurar dejaría el portapapeles del usuario con nuestro texto.
pub fn request_exit(window: Window) {
    EXIT_PENDING.store(true, Ordering::SeqCst);
    if BUSY.load(Ordering::SeqCst) {
        log::info!("Saliendo al terminar la acción en curso");
    } else {
        window.close();
    }
}

/// Respuesta desde el panel: traduce `text` a `target` (por ejemplo `en`),
/// trae Discord al frente y lo pega en su campo de mensaje, sin enviarlo.
/// Al terminar avisa a `done` con `done_msg` (`wParam` = 1 si salió bien).
pub fn reply(
    window: Window,
    discord: Window,
    target: String,
    text: String,
    done: Window,
    done_msg: u32,
) {
    if EXIT_PENDING.load(Ordering::SeqCst) || BUSY.swap(true, Ordering::SeqCst) {
        log::debug!("Respuesta ignorada: hay otra acción en curso");
        // SAFETY: solo encola un mensaje.
        unsafe { PostMessageW(done.hwnd(), done_msg, 0, 0) };
        return;
    }
    let spawned = thread::Builder::new()
        .name("mycena-respuesta".into())
        .spawn(move || {
            let _busy = BusyGuard(window);
            let result = send_reply(window, discord, &target, &text);
            if let Err(failure) = &result {
                log::warn!("Respuesta: {failure}");
                tray::notify(
                    window.hwnd(),
                    Notice::Warning,
                    "Mycena",
                    &failure.to_string(),
                );
            }
            // SAFETY: solo encola un mensaje; si el panel ya no existe, falla sin efectos.
            unsafe { PostMessageW(done.hwnd(), done_msg, usize::from(result.is_ok()), 0) };
        });
    if let Err(err) = spawned {
        BUSY.store(false, Ordering::SeqCst);
        log::error!("No se pudo crear el hilo de la respuesta: {err}");
    }
}

fn send_reply(window: Window, discord: Window, target: &str, text: &str) -> Result<(), Failure> {
    let start = Instant::now();
    let translated = match engine::translate_auto(target, text)? {
        Auto::Translated { text, .. } => text,
        // Ya estaba en ese idioma (o es "ok", "jaja"): va tal cual.
        Auto::Skipped => text.to_owned(),
    };
    let ms = start.elapsed().as_millis();
    // Enter se pulsó en el panel: si sigue apretado al llegar a Discord, lo enviaría.
    if !input::wait_keys_released(VK_RETURN, KEY_RELEASE_TIMEOUT) {
        return Err(Failure::KeysHeld);
    }
    // SAFETY: el panel (de este proceso) está al frente, así que Windows nos
    // deja pasarle el foco a Discord. Si la ventana ya no existe, falla.
    unsafe { SetForegroundWindow(discord.hwnd()) };
    if !input::wait_until(Duration::from_millis(500), || {
        foreground() == discord.hwnd() as usize
    }) {
        return Err(Failure::DiscordAway);
    }
    // Discord devuelve el foco a su campo de mensaje al activarse.
    thread::sleep(Duration::from_millis(120));
    if input::foreground_is_elevated() {
        return Err(Failure::Elevated);
    }
    let saved = save(window)?;
    paste(window, &translated, &saved.snapshot)?;
    log::info!("Respuesta: {} caracteres en {ms} ms", text.chars().count());
    Ok(())
}

struct BusyGuard(Window);

impl Drop for BusyGuard {
    fn drop(&mut self) {
        // Orden SeqCst junto con `request_exit`: al menos uno de los dos ve al
        // otro, así que la salida nunca se pierde.
        BUSY.store(false, Ordering::SeqCst);
        if EXIT_PENDING.load(Ordering::SeqCst) {
            self.0.close();
        }
    }
}

/// Modo ESCRIBIR: Ctrl+A, Ctrl+C, traducir, pegar encima. No envía Enter.
fn write(window: Window) -> Result<(), Failure> {
    prepare(Hotkey::Write)?;
    let saved = save(window)?;
    let original = match copy(window, true).and_then(|text| checked(text, Failure::NoText)) {
        Ok(text) => text,
        Err(failure) => {
            restore_if_changed(window, &saved);
            if matches!(failure, Failure::TooLong(_)) {
                // Ctrl+A dejó seleccionado algo grande (un documento entero) y
                // la siguiente tecla del usuario lo borraría. La flecha derecha
                // quita la selección sin cambiar nada más.
                input::send_key(VK_RIGHT);
            }
            return Err(failure);
        }
    };

    let start = Instant::now();
    let translated = match engine::translate(&settings::get().write_pair, &original) {
        Ok(text) => text,
        Err(err) => {
            // Lo copiado sigue en el portapapeles: hay que devolver el del usuario.
            restore_if_changed(window, &saved);
            return Err(err.into());
        }
    };
    let ms = start.elapsed().as_millis();
    paste(window, &translated, &saved.snapshot)?;
    log::info!(
        "Escribir: {} caracteres en {ms} ms",
        original.chars().count()
    );

    *LAST_WRITE.lock().unwrap_or_else(PoisonError::into_inner) = Some((foreground(), original));
    Ok(())
}

/// Modo LEER: copia la selección y muestra la traducción.
fn read(window: Window) -> Result<(), Failure> {
    prepare(Hotkey::Read)?;
    let saved = save(window)?;
    let copied = copy(window, false).and_then(|text| checked(text, Failure::NoSelection));
    restore_if_changed(window, &saved);
    let text = copied?;

    let start = Instant::now();
    let translated = engine::translate(&settings::get().read_pair, &text)?;
    let ms = start.elapsed().as_millis();
    log::info!("Leer: {} caracteres en {ms} ms", text.chars().count());
    // Temporal hasta el overlay (fase 4): el resultado sale en una notificación.
    tray::notify(window.hwnd(), Notice::Info, "Mycena · Leer", &translated);
    Ok(())
}

/// DESHACER: vuelve a poner el texto original del último modo escribir.
fn undo(window: Window) -> Result<(), Failure> {
    prepare(Hotkey::Undo)?;
    let mut last = LAST_WRITE.lock().unwrap_or_else(PoisonError::into_inner);
    let Some((written_in, original)) = last.as_ref() else {
        return Err(Failure::NothingToUndo);
    };
    // Evita pegar un mensaje viejo en otra conversación por error.
    if *written_in != foreground() {
        return Err(Failure::OtherWindow);
    }

    let saved = save(window)?;
    if !input::send_ctrl(VK_A) {
        return Err(Failure::Input);
    }
    paste(window, original, &saved.snapshot)?;
    *last = None;
    log::info!("Deshacer");
    Ok(())
}

/// Espera a que se suelten las teclas del atajo y comprueba que Windows nos
/// deje escribir en la ventana activa.
fn prepare(hotkey: Hotkey) -> Result<(), Failure> {
    if !input::wait_keys_released(hotkey.virtual_key(), KEY_RELEASE_TIMEOUT) {
        return Err(Failure::KeysHeld);
    }
    if input::foreground_is_elevated() {
        return Err(Failure::Elevated);
    }
    Ok(())
}

/// El portapapeles del usuario antes de tocarlo, y el contador en ese momento.
struct Saved {
    snapshot: Snapshot,
    sequence: u32,
}

fn save(window: Window) -> Result<Saved, Failure> {
    let snapshot = Clipboard::open(window.hwnd())?.snapshot();
    // Con el portapapeles ya cerrado: leer formatos con render diferido hace que
    // la app dueña los escriba en ese momento, y eso mueve el contador.
    Ok(Saved {
        snapshot,
        sequence: clipboard::sequence(),
    })
}

/// Vuelve a poner el contenido guardado. Los errores solo se registran: se
/// llama en caminos que ya terminaron o ya están fallando por otra causa.
fn restore(window: Window, snapshot: &Snapshot) {
    match Clipboard::open(window.hwnd()) {
        Ok(clipboard) => clipboard.restore(snapshot),
        Err(err) => log::warn!("No se pudo restaurar el portapapeles: {err}"),
    }
}

/// Restaura si algo cambió el portapapeles desde `save`, por ejemplo un Ctrl+C
/// que copió una imagen en vez de texto.
fn restore_if_changed(window: Window, saved: &Saved) {
    if clipboard::sequence() != saved.sequence {
        restore(window, &saved.snapshot);
    }
}

/// Envía Ctrl+C (precedido de Ctrl+A si `select_all`) y devuelve el texto
/// copiado. `None` si la app no copió texto: campo vacío, sin selección o
/// contenido que no es texto.
fn copy(window: Window, select_all: bool) -> Result<Option<String>, Failure> {
    let before = clipboard::sequence();
    if select_all && !input::send_ctrl(VK_A) {
        return Err(Failure::Input);
    }
    if !input::send_ctrl(VK_C) {
        return Err(Failure::Input);
    }
    if !input::wait_until(COPY_TIMEOUT, || clipboard::sequence() != before) {
        return Ok(None);
    }
    Ok(Clipboard::open(window.hwnd())?.text())
}

/// Pega `text` sobre la selección de la ventana activa y luego devuelve al
/// portapapeles lo que el usuario tenía.
fn paste(window: Window, text: &str, saved: &Snapshot) -> Result<(), Failure> {
    let set = Clipboard::open(window.hwnd())?.set_text(text);
    if let Err(err) = set {
        restore(window, saved);
        return Err(err.into());
    }
    // Se lee con el portapapeles ya cerrado: al cerrarlo, Windows agrega los
    // formatos sintetizados (CF_TEXT, CF_LOCALE...) y el contador avanza.
    let ours = clipboard::sequence();
    if !input::send_ctrl(VK_V) {
        restore(window, saved);
        return Err(Failure::Input);
    }
    thread::sleep(PASTE_SETTLE);
    if clipboard::sequence() == ours {
        restore(window, saved);
    } else {
        log::info!("El portapapeles cambió durante el pegado; no se restaura para no pisarlo");
    }
    Ok(())
}

/// Valida lo copiado: que haya texto y que no sea sospechosamente largo.
fn checked(text: Option<String>, empty: Failure) -> Result<String, Failure> {
    let text = text.filter(|t| !t.trim().is_empty()).ok_or(empty)?;
    let chars = text.chars().count();
    if chars > MAX_CHARS {
        return Err(Failure::TooLong(chars));
    }
    Ok(text)
}

fn foreground() -> usize {
    // SAFETY: solo consulta qué ventana está en primer plano.
    unsafe { GetForegroundWindow() as usize }
}

#[derive(Debug)]
enum Failure {
    KeysHeld,
    Elevated,
    NoText,
    NoSelection,
    TooLong(usize),
    NothingToUndo,
    OtherWindow,
    DiscordAway,
    Input,
    Clipboard(io::Error),
    Engine(EngineError),
}

impl From<io::Error> for Failure {
    fn from(err: io::Error) -> Self {
        Failure::Clipboard(err)
    }
}

impl From<EngineError> for Failure {
    fn from(err: EngineError) -> Self {
        Failure::Engine(err)
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::KeysHeld => write!(f, "Suelta las teclas del atajo y vuelve a intentar."),
            Failure::Elevated => write!(
                f,
                "La ventana activa corre como administrador y Windows no deja que Mycena le \
                 envíe teclas. Abre Mycena como administrador para usarla ahí."
            ),
            Failure::NoText => write!(
                f,
                "No encontré texto. Haz clic en el campo del chat, escribe tu mensaje y \
                 vuelve a pulsar Ctrl+Alt+T."
            ),
            Failure::NoSelection => {
                write!(
                    f,
                    "Selecciona el texto que quieres leer y pulsa Ctrl+Alt+R."
                )
            }
            Failure::TooLong(chars) => write!(
                f,
                "El texto tiene {chars} caracteres (máximo {MAX_CHARS}). ¿El cursor estaba en \
                 el campo del chat?"
            ),
            Failure::NothingToUndo => write!(f, "No hay ninguna traducción para deshacer."),
            Failure::OtherWindow => {
                write!(f, "Deshacer solo funciona en la ventana donde tradujiste.")
            }
            Failure::DiscordAway => write!(f, "No pude volver a Discord para pegar la respuesta."),
            Failure::Input => write!(f, "Windows bloqueó las teclas simuladas."),
            Failure::Clipboard(err) => write!(f, "No se pudo usar el portapapeles: {err}"),
            Failure::Engine(err) => err.fmt(f),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_rechaza_vacio_y_espacios() {
        assert!(matches!(
            checked(None, Failure::NoText),
            Err(Failure::NoText)
        ));
        assert!(matches!(
            checked(Some(" \r\n\t".into()), Failure::NoSelection),
            Err(Failure::NoSelection)
        ));
    }

    #[test]
    fn checked_limita_por_caracteres_no_por_bytes() {
        // 4000 "ñ" son 8000 bytes en UTF-8, pero 4000 caracteres: se aceptan.
        assert!(checked(Some("ñ".repeat(MAX_CHARS)), Failure::NoText).is_ok());
        assert!(matches!(
            checked(Some("a".repeat(MAX_CHARS + 1)), Failure::NoText),
            Err(Failure::TooLong(n)) if n == MAX_CHARS + 1
        ));
    }
}
