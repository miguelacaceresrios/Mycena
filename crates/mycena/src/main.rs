//! Mycena: app de bandeja con hotkeys, portapapeles, overlay y configuración.

// En release no hay consola: es una app de bandeja. En debug se conserva para ver logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod app;
mod autostart;
mod clipboard;
mod engine;
mod hotkeys;
mod input;
mod logger;
mod menu;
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
