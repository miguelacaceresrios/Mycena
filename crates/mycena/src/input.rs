//! Teclado simulado con `SendInput` y comprobaciones previas.

use std::time::{Duration, Instant};
use std::{mem, ptr, thread};

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, GetLastError, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VK_CONTROL, VK_DOWN, VK_LEFT,
    VK_LWIN, VK_MENU, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// Espera a que el usuario suelte Ctrl, Alt, Shift, Win y la tecla del atajo.
/// Si enviáramos Ctrl+A con Alt todavía apretado, la app recibiría Ctrl+Alt+A.
pub fn wait_keys_released(hotkey_key: u16, timeout: Duration) -> bool {
    let keys = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, hotkey_key];
    wait_until(timeout, || {
        // SAFETY: GetAsyncKeyState solo consulta el estado actual del teclado.
        // El bit alto (valor negativo) indica tecla apretada.
        !keys
            .iter()
            .any(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0)
    })
}

/// Repite `condition` cada 10 ms hasta que se cumpla o pase `timeout`.
pub fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if condition() {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Envía Ctrl+`vk` (por ejemplo Ctrl+C) a la ventana activa. Devuelve false si
/// Windows no aceptó los eventos (otro programa bloqueó la entrada).
pub fn send_ctrl(vk: u16) -> bool {
    send(&[
        key(VK_CONTROL, false),
        key(vk, false),
        key(vk, true),
        key(VK_CONTROL, true),
    ])
}

/// Envía una tecla suelta (pulsar y soltar) a la ventana activa.
pub fn send_key(vk: u16) -> bool {
    send(&[key(vk, false), key(vk, true)])
}

fn send(inputs: &[INPUT]) -> bool {
    // SAFETY: `inputs` es un slice válido de INPUT y cbSize es su tamaño real.
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            mem::size_of::<INPUT>() as i32,
        )
    };
    sent == inputs.len() as u32
}

fn key(vk: u16, up: bool) -> INPUT {
    // Además de la tecla virtual se manda el scan code: algunas apps leen ese.
    // SAFETY: MapVirtualKeyW solo traduce códigos con la distribución actual.
    let scan = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) } as u16;
    let mut flags = if up { KEYEVENTF_KEYUP } else { 0 };
    // Las flechas comparten scan code con el teclado numérico: sin la marca de
    // tecla extendida, con Bloq Num activo → podría llegar como un "6".
    if matches!(vk, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Si la ventana activa pertenece a un proceso con más privilegios que el
/// nuestro (por ejemplo, un juego abierto como administrador). Windows (UIPI)
/// descarta en silencio las teclas que les enviamos, sin ningún error, así que
/// hay que detectarlo antes para poder avisar.
pub fn foreground_is_elevated() -> bool {
    // SAFETY: GetCurrentProcess devuelve un pseudo-handle que no se cierra.
    if token_elevated(unsafe { GetCurrentProcess() }) == Some(true) {
        return false; // Mycena como administrador puede escribir en cualquier ventana.
    }
    // SAFETY: consultas sin efectos; `pid` es una variable local válida.
    let process = unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)
    };
    if process.is_null() {
        return false; // No se puede saber: se intenta igual.
    }
    let elevated = token_elevated(process).unwrap_or_else(|| {
        // Abrir el token de un proceso elevado desde uno normal da acceso
        // denegado: eso mismo indica que está elevado.
        // SAFETY: lee el último error de este hilo, justo después del intento.
        unsafe { GetLastError() == ERROR_ACCESS_DENIED }
    });
    // SAFETY: `process` es un handle válido abierto arriba.
    unsafe { CloseHandle(process) };
    elevated
}

/// `Some(true)` si el proceso corre elevado; `None` si no se pudo consultar.
fn token_elevated(process: HANDLE) -> Option<bool> {
    let mut token = ptr::null_mut();
    // SAFETY: `process` es válido y `token` es una variable local donde se
    // escribe el handle, que se cierra abajo.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut len = 0;
    // SAFETY: el buffer es un TOKEN_ELEVATION propio y se pasa su tamaño exacto.
    let ok = unsafe {
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&raw mut elevation).cast(),
            mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        ok
    };
    (ok != 0).then_some(elevation.TokenIsElevated != 0)
}
