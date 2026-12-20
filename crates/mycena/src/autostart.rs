//! "Iniciar con Windows": un valor en `HKCU\...\Run` con la ruta del exe.
//! Es por usuario y no requiere permisos de administrador.

use std::ptr;

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::w;

use crate::wstr;

const RUN_KEY: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: *const u16 = w!("Mycena");

/// Si está activado *para este exe*: si el usuario movió la carpeta de Mycena,
/// la entrada vieja apunta a otro lado y se muestra como desactivado.
pub fn is_enabled() -> bool {
    let Some(expected) = command() else {
        return false;
    };
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: `buf` es escribible y `size` indica su tamaño en bytes; las
    // cadenas son estáticas con NUL.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE,
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS {
        return false;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).eq_ignore_ascii_case(&expected)
}

pub fn set(enabled: bool) -> bool {
    let status = if enabled {
        let Some(command) = command() else {
            return false;
        };
        let data = wstr::to_wide(&command);
        // SAFETY: `data` es UTF-16 con NUL y vive durante la llamada; el tamaño
        // va en bytes e incluye el NUL, como pide REG_SZ.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                VALUE,
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            )
        }
    } else {
        // SAFETY: cadenas estáticas con NUL; si el valor no existe, solo falla.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE) }
    };
    if status != ERROR_SUCCESS {
        log::warn!("No se pudo cambiar el inicio con Windows (código {status})");
    }
    status == ERROR_SUCCESS
}

/// Ruta del exe entre comillas: la carpeta puede tener espacios.
fn command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\"", exe.to_str()?))
}
