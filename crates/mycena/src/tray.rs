//! Ícono en la bandeja con `Shell_NotifyIcon` y su menú contextual.

use std::sync::atomic::{AtomicPtr, Ordering};
use std::{mem, ptr};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_NOSOUND, NIIF_WARNING,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LoadIconW, LoadImageW,
    SM_CXSMICON, SM_CYSMICON, WM_APP, WM_CONTEXTMENU,
};
use windows_sys::core::PCWSTR;

use mycena_core::lang::pair_label;

use crate::wstr;

/// Mensaje que el shell nos envía con los eventos del ícono.
pub const WM_TRAY: u32 = WM_APP + 1;

/// Un solo ícono por ventana; se identifica por `(hwnd, uID)`. No usamos
/// `guidItem` porque Windows ata ese GUID a la ruta del exe, y Mycena es portable.
const ICON_ID: u32 = 1;

const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

/// `MAKEINTRESOURCEW(1)`: el grupo de ícono que `build.rs` incrusta en el exe.
const ICON_RESOURCE: PCWSTR = ptr::without_provenance(1);

/// Ícono de la app: se carga una vez y se reutiliza (también al reiniciarse
/// Explorer). Vive lo que vive el proceso, así que nunca se destruye.
static ICON: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(ptr::null_mut());

fn base_data(hwnd: HWND) -> NOTIFYICONDATAW {
    // SAFETY: NOTIFYICONDATAW solo contiene enteros, arrays y punteros; todo en
    // cero es un valor válido (punteros nulos, cadenas vacías).
    let mut nid: NOTIFYICONDATAW = unsafe { mem::zeroed() };
    nid.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = ICON_ID;
    nid
}

/// Agrega el ícono. También se llama cuando Explorer se reinicia y la bandeja
/// se crea de nuevo vacía (mensaje `TaskbarCreated`).
pub fn add(hwnd: HWND) -> bool {
    let mut nid = base_data(hwnd);
    // Con la versión 4 el tooltip estándar solo aparece si se pide NIF_SHOWTIP.
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = app_icon();
    wstr::copy_to(&mut nid.szTip, &tip_text());
    nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;

    // SAFETY: `nid` está completamente inicializada y `cbSize` corresponde a la
    // estructura que pasamos; el shell la copia durante la llamada.
    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) } != 0;
    // Versión 4: el callback trae el evento en LOWORD(lParam) y las coordenadas
    // del ancla en wParam, lo que permite abrir el menú también con el teclado.
    // SAFETY: igual que arriba.
    added && unsafe { Shell_NotifyIconW(NIM_SETVERSION, &nid) } != 0
}

fn app_icon() -> HICON {
    let cached = ICON.load(Ordering::Relaxed);
    if !cached.is_null() {
        return cached;
    }
    // Tamaño de ícono chico para el DPI del sistema (16 px al 100 %, 24 px al
    // 150 %…); LoadImageW elige la imagen del .ico que mejor encaja.
    // SAFETY: el módulo es el propio exe y el recurso es un id numérico; si no
    // existe, LoadImageW devuelve NULL.
    let mut icon = unsafe {
        LoadImageW(
            GetModuleHandleW(ptr::null()),
            ICON_RESOURCE,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        )
    };
    if icon.is_null() {
        log::warn!("No se pudo cargar el ícono de Mycena; se usa el genérico");
        // SAFETY: IDI_APPLICATION es un ícono de sistema compartido; no se libera.
        icon = unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) };
    }
    ICON.store(icon, Ordering::Relaxed);
    icon
}

/// Tooltip: los atajos y los idiomas en uso.
fn tip_text() -> String {
    let settings = crate::settings::get();
    format!(
        "Mycena\nCtrl+Alt+T: {}\nCtrl+Alt+R: {}",
        pair_label(&settings.write_pair),
        pair_label(&settings.read_pair)
    )
}

/// Actualiza el tooltip tras cambiar de idioma o pausar.
pub fn refresh_tip(hwnd: HWND, paused: bool) {
    let mut nid = base_data(hwnd);
    nid.uFlags = NIF_TIP | NIF_SHOWTIP;
    let text = if paused {
        "Mycena (en pausa)".to_owned()
    } else {
        tip_text()
    };
    wstr::copy_to(&mut nid.szTip, &text);
    // SAFETY: igual que en `add`.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
}

pub fn remove(hwnd: HWND) {
    let nid = base_data(hwnd);
    // SAFETY: `nid` identifica nuestro ícono; si ya no existe, la llamada falla sin efectos.
    unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
}

#[derive(Clone, Copy)]
pub enum Notice {
    Info,
    Warning,
}

/// Notificación breve junto al ícono (en Windows 10/11 aparece como toast).
/// Se puede llamar desde cualquier hilo: es un mensaje al proceso de Explorer.
pub fn notify(hwnd: HWND, notice: Notice, title: &str, text: &str) {
    let mut nid = base_data(hwnd);
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = match notice {
        Notice::Info => NIIF_INFO | NIIF_NOSOUND,
        Notice::Warning => NIIF_WARNING,
    };
    wstr::copy_to(&mut nid.szInfoTitle, title);
    wstr::copy_to(&mut nid.szInfo, text);
    // SAFETY: igual que en `add`.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
}

/// Si el evento del ícono debe abrir el menú: clic derecho, clic izquierdo o
/// Enter/Espacio con el ícono enfocado por teclado.
pub fn is_menu_event(lparam: isize) -> bool {
    let event = (lparam as u32) & 0xFFFF;
    matches!(event, WM_CONTEXTMENU | NIN_SELECT | NIN_KEYSELECT)
}

/// Coordenadas del ancla que vienen en `wParam` con la versión 4. Son con signo:
/// en multi-monitor pueden ser negativas (monitor a la izquierda del principal).
pub fn anchor(wparam: usize) -> (i32, i32) {
    let x = (wparam & 0xFFFF) as u16 as i16;
    let y = ((wparam >> 16) & 0xFFFF) as u16 as i16;
    (i32::from(x), i32::from(y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_con_coordenadas_negativas() {
        // Monitor a la izquierda del principal: x = -1000, y = 1040.
        let wparam = (1040usize << 16) | (-1000i16 as u16 as usize);
        assert_eq!(anchor(wparam), (-1000, 1040));
    }

    #[test]
    fn eventos_que_abren_el_menu() {
        assert!(is_menu_event(WM_CONTEXTMENU as isize));
        assert!(is_menu_event(NIN_SELECT as isize));
        assert!(is_menu_event(NIN_KEYSELECT as isize));
        // El id del ícono va en la palabra alta y no debe afectar.
        assert!(is_menu_event(
            ((ICON_ID as isize) << 16) | WM_CONTEXTMENU as isize
        ));
        assert!(!is_menu_event(0x0200)); // WM_MOUSEMOVE
    }
}
