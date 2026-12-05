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
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetSystemMetrics, HICON, IDI_APPLICATION,
    IMAGE_ICON, LR_DEFAULTCOLOR, LoadIconW, LoadImageW, MF_GRAYED, MF_SEPARATOR, MF_STRING,
    PostMessageW, SM_CXSMICON, SM_CYSMICON, SM_MENUDROPALIGNMENT, SetForegroundWindow,
    TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP,
    WM_CONTEXTMENU, WM_NULL,
};
use windows_sys::core::PCWSTR;
use windows_sys::w;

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

pub enum MenuCommand {
    OpenLog,
    Exit,
}

// Ids de los ítems del menú. 0 queda reservado: es lo que devuelve
// `TrackPopupMenu` cuando se cierra sin elegir nada.
const CMD_OPEN_LOG: usize = 1;
const CMD_EXIT: usize = 2;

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
    wstr::copy_to(
        &mut nid.szTip,
        "Mycena\nCtrl+Alt+T escribir · Ctrl+Alt+R leer",
    );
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

/// Muestra el menú en `(x, y)` y devuelve el comando elegido. Bloquea hasta que
/// el menú se cierra (corre su propio loop modal, que sigue despachando mensajes).
pub fn show_menu(hwnd: HWND, x: i32, y: i32) -> Option<MenuCommand> {
    // SAFETY: crea un menú vacío sin dueño; se destruye abajo.
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return None;
    }
    let title = wstr::to_wide(concat!("Mycena ", env!("CARGO_PKG_VERSION")));
    // SAFETY: `menu` es válido y los textos son UTF-16 con NUL; AppendMenuW los copia.
    unsafe {
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, title.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(menu, MF_STRING, CMD_OPEN_LOG, w!("Abrir log"));
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(menu, MF_STRING, CMD_EXIT, w!("Salir"));
    }

    // SAFETY: GetSystemMetrics solo lee configuración del sistema.
    let align = if unsafe { GetSystemMetrics(SM_MENUDROPALIGNMENT) } != 0 {
        TPM_RIGHTALIGN
    } else {
        TPM_LEFTALIGN
    };
    // Rareza documentada de Win32: si nuestra ventana no está en primer plano al
    // abrir el menú, este no se cierra al hacer clic afuera. Y el WM_NULL de
    // después evita que el siguiente menú se cierre solo.
    // SAFETY: `menu` y `hwnd` son válidos; TPM_RETURNCMD hace que TrackPopupMenu
    // devuelva el id elegido en vez de enviar WM_COMMAND.
    let cmd = unsafe {
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | align,
            x,
            y,
            0,
            hwnd,
            ptr::null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        cmd
    };

    match cmd as usize {
        CMD_OPEN_LOG => Some(MenuCommand::OpenLog),
        CMD_EXIT => Some(MenuCommand::Exit),
        _ => None,
    }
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
