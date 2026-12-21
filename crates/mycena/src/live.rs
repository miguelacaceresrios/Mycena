//! Traducción en vivo de Discord para el panel lateral.
//!
//! Un hilo propio lee los mensajes visibles (ver `discord`), detecta los que
//! están en otro idioma y los traduce con el motor. El resultado queda en
//! [`snapshot`] y se avisa al panel con [`WM_LIVE_UPDATE`].
//!
//! Solo trabaja con el panel activado y Discord (o el panel) al frente; si
//! no, duerme en una variable de condición y no gasta CPU. Nada se guarda en
//! disco: la caché de traducciones vive en memoria y se pierde al salir.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use std::{mem, ptr};

use windows_sys::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowTextW, IsIconic, PostMessageW,
    WM_APP,
};

use crate::discord::{Message, Reader};
use crate::engine::{self, Auto, EngineError};
use crate::settings;

/// Aviso al panel: hay un [`snapshot`] nuevo.
pub const WM_LIVE_UPDATE: u32 = WM_APP + 10;

/// Cada cuánto se mira si Discord sigue al frente o se movió.
const TICK: Duration = Duration::from_millis(250);
/// Cada cuánto se vuelven a leer los mensajes (leer cuesta ~0,4 s a Discord).
const READ_EVERY: Duration = Duration::from_millis(1200);
/// Tope de la caché de traducciones; al pasarlo se vacía (los visibles se
/// vuelven a traducir, el resto ya no importa).
const CACHE_MAX: usize = 3000;

/// Una traducción para mostrar.
#[derive(Clone, PartialEq)]
pub struct Entry {
    pub author: String,
    /// Idioma original (`en`, `pt`...).
    pub from: String,
    pub text: String,
}

#[derive(Clone, Default, PartialEq)]
pub struct Snapshot {
    /// Ventana de Discord y su posición, si está al frente (o lo está el panel).
    /// El rectángulo va como `[left, top, right, bottom]`.
    pub discord: Option<(isize, [i32; 4])>,
    /// Traducciones de los mensajes visibles en otro idioma, de arriba abajo.
    pub entries: Vec<Entry>,
    /// Aviso para el pie del panel (paquete faltante, error del motor...).
    pub notice: Option<String>,
    /// Ya se leyó Discord al menos una vez desde que se activó.
    pub ready: bool,
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static PANEL: AtomicIsize = AtomicIsize::new(0);
static SNAPSHOT: Mutex<Option<Snapshot>> = Mutex::new(None);
static WAKE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

/// La ventana del panel, para avisarle y para reconocerla en primer plano.
pub fn set_panel(hwnd: HWND) {
    PANEL.store(hwnd as isize, Ordering::SeqCst);
}

pub fn snapshot() -> Snapshot {
    lock_snapshot().clone().unwrap_or_default()
}

fn lock_snapshot() -> MutexGuard<'static, Option<Snapshot>> {
    SNAPSHOT.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// Activa o desactiva la traducción en vivo. Al activarla por primera vez
/// arranca el hilo.
pub fn set_enabled(enabled: bool) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    ENABLED.store(enabled, Ordering::SeqCst);
    if enabled && !STARTED.swap(true, Ordering::SeqCst) {
        let spawned = thread::Builder::new()
            .name("mycena-vivo".into())
            .spawn(worker);
        if let Err(err) = spawned {
            STARTED.store(false, Ordering::SeqCst);
            log::error!("No se pudo crear el hilo de traducción en vivo: {err}");
        }
    }
    if !enabled {
        publish(Snapshot::default());
    }
    WAKE.1.notify_all();
}

fn publish(snapshot: Snapshot) {
    let changed = {
        let mut slot = lock_snapshot();
        let changed = slot.as_ref() != Some(&snapshot);
        *slot = Some(snapshot);
        changed
    };
    let panel = PANEL.load(Ordering::SeqCst);
    if changed && panel != 0 {
        // SAFETY: solo encola un mensaje; si el panel ya no existe, falla sin efectos.
        unsafe { PostMessageW(panel as HWND, WM_LIVE_UPDATE, 0, 0) };
    }
}

fn worker() {
    // SAFETY: inicializa COM (multihilo) en este hilo, que vive lo que el proceso.
    let _ = unsafe {
        windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        )
    };
    let reader = match Reader::new() {
        Ok(reader) => reader,
        Err(err) => {
            log::error!("UI Automation no disponible: {err}");
            return;
        }
    };

    // id del mensaje → traducción (`None`: no hacía falta traducirlo).
    let mut cache: HashMap<String, Option<(String, String)>> = HashMap::new();
    let mut messages: Vec<Message> = Vec::new();
    let mut last_read: Option<Instant> = None;
    let mut last_discord: isize = 0;
    let mut notice: Option<String> = None;
    let mut last_target = String::new();

    loop {
        if !is_enabled() {
            let guard = WAKE.0.lock().unwrap_or_else(PoisonError::into_inner);
            drop(
                WAKE.1
                    .wait_while(guard, |()| !is_enabled())
                    .unwrap_or_else(PoisonError::into_inner),
            );
            last_read = None;
            continue;
        }

        let Some(discord) = active_discord(&mut last_discord) else {
            publish(Snapshot::default());
            let guard = WAKE.0.lock().unwrap_or_else(PoisonError::into_inner);
            drop(
                WAKE.1
                    .wait_timeout(guard, TICK)
                    .unwrap_or_else(PoisonError::into_inner),
            );
            continue;
        };
        let rect = window_rect(discord);

        let due = last_read.is_none_or(|t| t.elapsed() >= READ_EVERY);
        if due {
            match reader.read(discord) {
                Ok(read) => messages = read,
                Err(err) => log::debug!("No se pudo leer Discord: {err}"),
            }
            last_read = Some(Instant::now());
        }

        // Primero los más recientes (abajo), publicando a medida que se
        // traducen: el panel se va llenando en vez de quedarse en blanco.
        let target = my_language();
        if target != last_target {
            // Cambió el sentido (⇄): lo traducido era para el otro idioma.
            cache.clear();
            notice = None;
            last_target.clone_from(&target);
        }
        for message in messages.iter().rev() {
            if cache.contains_key(&message.id) || !is_enabled() {
                continue;
            }
            match engine::translate_auto(&target, &message.text) {
                Ok(Auto::Translated { from, text }) => {
                    cache.insert(message.id.clone(), Some((from, text)));
                }
                Ok(Auto::Skipped) => {
                    cache.insert(message.id.clone(), None);
                }
                Err(EngineError::MissingModel(pair)) => {
                    notice = Some(format!(
                        "Falta el paquete {} para traducir algunos mensajes.",
                        mycena_core::lang::pair_label(&pair)
                    ));
                    cache.insert(message.id.clone(), None);
                }
                Err(err) => {
                    log::warn!("Traducción en vivo: {err}");
                    notice = Some(err.to_string());
                    break; // el motor falló: se reintenta en la próxima lectura
                }
            }
            publish(build(discord, rect, &messages, &cache, &notice));
        }
        if cache.len() > CACHE_MAX {
            cache.clear();
        }
        publish(build(discord, rect, &messages, &cache, &notice));

        let guard = WAKE.0.lock().unwrap_or_else(PoisonError::into_inner);
        drop(
            WAKE.1
                .wait_timeout(guard, TICK)
                .unwrap_or_else(PoisonError::into_inner),
        );
    }
}

fn build(
    discord: isize,
    rect: RECT,
    messages: &[Message],
    cache: &HashMap<String, Option<(String, String)>>,
    notice: &Option<String>,
) -> Snapshot {
    // Mensajes seguidos de la misma persona van en una sola tarjeta, como
    // los agrupa Discord. Un mensaje en tu idioma en medio corta el grupo.
    let mut entries: Vec<Entry> = Vec::new();
    let mut open = false;
    for m in messages {
        let Some((from, text)) = cache.get(&m.id).and_then(Option::as_ref) else {
            open = false;
            continue;
        };
        match entries.last_mut() {
            Some(last) if open && last.author == m.author && last.from == *from => {
                last.text.push('\n');
                last.text.push_str(text);
            }
            _ => entries.push(Entry {
                author: m.author.clone(),
                from: from.clone(),
                text: text.clone(),
            }),
        }
        open = true;
    }
    Snapshot {
        discord: Some((discord, [rect.left, rect.top, rect.right, rect.bottom])),
        entries,
        notice: notice.clone(),
        ready: true,
    }
}

/// Tu idioma: el de origen de lo que escribes (`es-en` → `es`). Así el
/// panel sirve en los dos sentidos: quien escribe en inglés (`en-es`) ve
/// traducidos los mensajes en español.
pub fn my_language() -> String {
    let pair = settings::get().write_pair;
    pair.split_once('-')
        .map_or("es", |(from, _)| from)
        .to_owned()
}

/// Discord, si está al frente (o lo está el panel y Discord sigue abierto).
fn active_discord(last: &mut isize) -> Option<isize> {
    // SAFETY: consultas de solo lectura sobre ventanas; si dejaron de
    // existir, devuelven 0 o fallan sin efectos.
    unsafe {
        let foreground = GetForegroundWindow() as isize;
        if foreground == 0 {
            return None;
        }
        if foreground == PANEL.load(Ordering::SeqCst) {
            return (*last != 0 && IsIconic(*last as HWND) == 0 && is_discord(*last))
                .then_some(*last);
        }
        if is_discord(foreground) && IsIconic(foreground as HWND) == 0 {
            *last = foreground;
            return Some(foreground);
        }
        None
    }
}

/// Ventana principal de Discord: Chromium y título que termina en "Discord".
pub fn is_discord(hwnd: isize) -> bool {
    let mut class = [0u16; 64];
    let mut title = [0u16; 256];
    // SAFETY: búferes locales escribibles con su largo; `hwnd` puede no
    // existir, en cuyo caso las funciones devuelven 0.
    let (class_len, title_len) = unsafe {
        (
            GetClassNameW(hwnd as HWND, class.as_mut_ptr(), class.len() as i32),
            GetWindowTextW(hwnd as HWND, title.as_mut_ptr(), title.len() as i32),
        )
    };
    String::from_utf16_lossy(&class[..class_len.max(0) as usize]) == "Chrome_WidgetWin_1"
        && String::from_utf16_lossy(&title[..title_len.max(0) as usize]).ends_with("Discord")
}

fn window_rect(hwnd: isize) -> RECT {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // El borde visible (sin el margen invisible de redimensionar que suma
    // GetWindowRect en Windows 10/11); si DWM no responde, el de siempre.
    // SAFETY: `rect` es escribible y del tamaño indicado; si la ventana no
    // existe, las llamadas fallan sin efectos.
    unsafe {
        let ok = DwmGetWindowAttribute(
            hwnd as HWND,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            ptr::from_mut(&mut rect).cast(),
            mem::size_of::<RECT>() as u32,
        );
        if ok != 0 {
            GetWindowRect(hwnd as HWND, &mut rect);
        }
    }
    rect
}
