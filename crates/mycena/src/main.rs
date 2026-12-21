//! Mycena: app de bandeja con hotkeys, portapapeles, overlay y configuración.

// En release no hay consola: es una app de bandeja. En debug se conserva para ver logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod app;
mod autostart;
mod clipboard;
mod discord;
mod engine;
mod hotkeys;
mod input;
mod live;
mod logger;
mod menu;
mod models;
mod panel;
mod paths;
mod settings;
mod tray;
mod wstr;

use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
use windows_sys::w;

fn main() {
    // Diagnóstico del lector de Discord: no imprime el contenido de los mensajes.
    if std::env::args().any(|a| a == "--probe-discord") {
        probe_discord();
        return;
    }
    // Antes que el logger: una segunda instancia no debe vaciar el log de la primera.
    if !is_first_instance() {
        // SAFETY: cadenas estáticas UTF-16 con NUL; sin ventana dueña.
        unsafe {
            MessageBoxW(
                ptr::null_mut(),
                w!("Mycena ya está en ejecución. Búscala en la bandeja del sistema."),
                w!("Mycena"),
                MB_OK | MB_ICONINFORMATION,
            )
        };
        return;
    }

    logger::init();
    log::info!("Mycena {} iniciando", env!("CARGO_PKG_VERSION"));
    // Con `panic = "abort"` un panic cierra la app sin dejar rastro: el hook
    // corre antes del abort y deja el mensaje y la ubicación en el log.
    std::panic::set_hook(Box::new(|info| {
        log::error!("{info}");
        log::logger().flush();
    }));

    // SAFETY: llamadas de configuración del proceso, hechas antes de crear
    // cualquier ventana y sin punteros de por medio.
    unsafe {
        // Per-monitor v2: Windows no estira nuestros menús (ni el futuro
        // overlay) como bitmaps borrosos cuando el escalado es mayor al 100 %.
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // ShellExecuteW puede delegar en extensiones COM del shell, así que su
        // documentación pide COM inicializado (STA) en el hilo que la llama.
        CoInitializeEx(
            ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
    }

    if let Err(err) = app::run() {
        log::error!("Error fatal al iniciar: {err}");
    }
    log::info!("Mycena cerrada");
}

/// Evita dos instancias: la segunda no podría registrar los atajos. El mutex es
/// por sesión de usuario (`Local\`) y Windows lo libera al terminar el proceso.
fn is_first_instance() -> bool {
    // SAFETY: nombre UTF-16 estático; sin atributos de seguridad. El handle se
    // deja abierto a propósito: el mutex debe vivir lo que vive el proceso.
    let handle = unsafe { CreateMutexW(ptr::null(), 0, w!("Local\\Mycena.SingleInstance")) };
    // SAFETY: solo lee el último error del hilo, justo después de CreateMutexW.
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    // Si CreateMutexW falla por otro motivo, se arranca igual: mejor una
    // instancia de más que ninguna.
    handle.is_null() || !already_exists
}

fn probe_discord() {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;
    // SAFETY: inicializa COM en este hilo, que termina con el proceso.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let Some(hwnd) = find_discord() else {
        println!("Discord no está abierto");
        return;
    };
    let _ = FindWindowW;
    let reader = match discord::Reader::new() {
        Ok(reader) => reader,
        Err(err) => return println!("UI Automation no disponible: {err}"),
    };
    match reader.diagnose(hwnd) {
        Ok(summary) => println!("{summary}"),
        Err(err) => println!("diagnóstico: error {err}"),
    }
    for round in 1..=3 {
        let start = std::time::Instant::now();
        match reader.read(hwnd) {
            Ok(messages) => {
                println!(
                    "ronda {round}: {} mensajes visibles en {} ms",
                    messages.len(),
                    start.elapsed().as_millis()
                );
                for m in &messages {
                    let lines = m.text.lines().count();
                    println!(
                        "  id ...{} autor={} car. texto={} car. en {lines} línea(s)",
                        &m.id[m.id.len().saturating_sub(4)..],
                        m.author.chars().count(),
                        m.text.chars().count()
                    );
                }
            }
            Err(err) => println!("ronda {round}: error {err}"),
        }
    }
}

/// Ventana principal de Discord: clase de Chromium y título terminado en "Discord".
fn find_discord() -> Option<isize> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, IsWindowVisible,
    };
    extern "system" fn visit(hwnd: HWND, found: LPARAM) -> i32 {
        let mut buf = [0u16; 256];
        // SAFETY: `buf` es escribible y su largo se pasa; `found` apunta al
        // `Option<isize>` local de `find_discord`, vivo durante EnumWindows.
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
            if String::from_utf16_lossy(&buf[..len]).ends_with("Discord") {
                *(found as *mut Option<isize>) = Some(hwnd as isize);
                return 0;
            }
        }
        1
    }
    let mut found: Option<isize> = None;
    // SAFETY: el callback solo escribe en `found`, que vive hasta el final.
    unsafe { EnumWindows(Some(visit), &mut found as *mut _ as LPARAM) };
    found
}
