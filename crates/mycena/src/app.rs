//! Ventana oculta de la app y loop de mensajes Win32.
//!
//! Todo el estado de UI vive en el hilo principal: el procedimiento de ventana
//! (`wndproc`) recibe atajos, eventos de la bandeja y avisos del sistema.

use std::sync::atomic::{AtomicU32, Ordering};
use std::{fs, io, mem, ptr};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SW_SHOWNORMAL, TranslateMessage, WM_DESTROY, WM_HOTKEY,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows_sys::w;

use crate::actions::{self, Window};
use crate::hotkeys::{self, Hotkey};
use crate::tray::{self, MenuCommand, Notice};
use crate::{logger, paths, wstr};

/// Id del mensaje "TaskbarCreated", que Explorer difunde al reiniciarse. Se
/// obtiene en tiempo de ejecución con `RegisterWindowMessageW`.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

/// Crea la ventana, el ícono y los atajos, y corre el loop hasta "Salir".
pub fn run() -> io::Result<()> {
    let class_name = w!("Mycena.Main");
    // SAFETY: NULL pide el handle del módulo del propio exe; no se libera.
    let instance = unsafe { GetModuleHandleW(ptr::null()) };

    // SAFETY: WNDCLASSW solo contiene enteros y punteros; todo en cero es válido
    // (sin ícono, cursor ni fondo, que una ventana invisible no necesita).
    let mut class: WNDCLASSW = unsafe { mem::zeroed() };
    class.lpfnWndProc = Some(wndproc);
    class.hInstance = instance;
    class.lpszClassName = class_name;
    // SAFETY: `class` está inicializada y sus cadenas son estáticas.
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err(io::Error::last_os_error());
    }

    // Ventana top-level que nunca se muestra, en lugar de una message-only
    // (HWND_MESSAGE): esas no reciben mensajes de difusión como "TaskbarCreated"
    // (sin él, el ícono desaparece para siempre si Explorer se reinicia) ni
    // WM_SETTINGCHANGE (cambio de tema claro/oscuro). WS_EX_TOOLWINDOW evita
    // que aparezca en la barra de tareas o en Alt+Tab.
    // SAFETY: la clase acaba de registrarse con este `instance`; los demás
    // parámetros son constantes o nulos permitidos.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name,
            w!("Mycena"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null(),
        )
    };
    if hwnd.is_null() {
        return Err(io::Error::last_os_error());
    }

    // SAFETY: cadena estática UTF-16 con NUL.
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    TASKBAR_CREATED.store(taskbar_created, Ordering::Relaxed);

    // Al iniciar con Windows, Explorer puede no estar listo todavía; en ese caso
    // el ícono se agrega cuando llegue "TaskbarCreated".
    if !tray::add(hwnd) {
        log::warn!("No se pudo agregar el ícono de la bandeja; se reintentará con TaskbarCreated");
    }

    // Windows 11 esconde los íconos nuevos en la flecha de la bandeja: sin este
    // aviso, la primera vez parece que la app no abrió.
    if is_first_run() {
        tray::notify(
            hwnd,
            Notice::Info,
            "Mycena está lista",
            "Vive en la bandeja, junto al reloj. Escribe un mensaje en cualquier chat y pulsa \
             Ctrl+Alt+T para traducirlo; para leer, selecciona un texto y pulsa Ctrl+Alt+R.",
        );
    }

    let failed = hotkeys::register_all(hwnd);
    if !failed.is_empty() {
        let names: Vec<_> = failed.iter().map(|h| h.label()).collect();
        let text = format!("Otra app ya usa: {}", names.join(", "));
        tray::notify(hwnd, Notice::Warning, "Atajos no disponibles", &text);
    }

    log::info!("Listo");
    message_loop();
    Ok(())
}

fn message_loop() {
    // SAFETY: MSG es POD; todo en cero es válido y GetMessageW la sobrescribe.
    let mut msg: MSG = unsafe { mem::zeroed() };
    // GetMessageW bloquea el hilo hasta que llega un mensaje: 0 % de CPU en
    // reposo. Devuelve 0 con WM_QUIT y -1 si hay error; ambos terminan el loop.
    // SAFETY: `msg` es válida y exclusiva; NULL = mensajes de cualquier ventana del hilo.
    while unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) } > 0 {
        // SAFETY: `msg` acaba de ser llenada por GetMessageW.
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            if let Some(hotkey) = Hotkey::from_id(wparam) {
                log::info!("Atajo pulsado: {}", hotkey.label());
                actions::run(Window(hwnd), hotkey);
            }
            0
        }
        tray::WM_TRAY => {
            if tray::is_menu_event(lparam) {
                let (x, y) = tray::anchor(wparam);
                match tray::show_menu(hwnd, x, y) {
                    Some(MenuCommand::OpenLog) => open_log(),
                    Some(MenuCommand::Exit) => {
                        log::info!("Saliendo desde el menú");
                        actions::request_exit(Window(hwnd));
                    }
                    None => {}
                }
            }
            0
        }
        WM_DESTROY => {
            hotkeys::unregister_all(hwnd);
            tray::remove(hwnd);
            // SAFETY: encola WM_QUIT en este hilo para terminar el loop.
            unsafe { PostQuitMessage(0) };
            0
        }
        _ if msg != 0 && msg == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            log::info!("Explorer se reinició; agregando el ícono de nuevo");
            tray::add(hwnd);
            0
        }
        // SAFETY: procesamiento por defecto con los mismos argumentos recibidos.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Primera vez que Mycena corre para este usuario: todavía no existe su carpeta
/// de configuración. Se crea acá mismo, así que solo es cierto una vez.
fn is_first_run() -> bool {
    let Some(dir) = paths::config_dir() else {
        return false;
    };
    !dir.exists() && fs::create_dir_all(&dir).is_ok()
}

fn open_log() {
    let Some(path) = logger::log_path() else {
        return;
    };
    let path = wstr::to_wide(&path);
    // SAFETY: cadenas UTF-16 con NUL válidas durante la llamada; COM ya está
    // inicializado en este hilo (ver main), como pide ShellExecuteW.
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            w!("open"),
            path.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW devuelve un valor mayor que 32 si tuvo éxito.
    if result as usize <= 32 {
        log::warn!("No se pudo abrir el log (código {})", result as usize);
    }
}
