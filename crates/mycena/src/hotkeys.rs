//! Atajos globales con `RegisterHotKey`.
//!
//! `RegisterHotKey` no instala hooks: Windows solo nos avisa con `WM_HOTKEY`
//! cuando se pulsa exactamente una de estas combinaciones. El resto del teclado
//! nunca pasa por Mycena.

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_L, VK_R, VK_T, VK_Z,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hotkey {
    Write,
    Read,
    CycleLanguage,
    Undo,
}

impl Hotkey {
    pub const ALL: [Hotkey; 4] = [
        Hotkey::Write,
        Hotkey::Read,
        Hotkey::CycleLanguage,
        Hotkey::Undo,
    ];

    /// Id para `RegisterHotKey`; Windows lo devuelve en el `wParam` de `WM_HOTKEY`.
    fn id(self) -> i32 {
        self as i32 + 1
    }

    pub fn from_id(id: usize) -> Option<Hotkey> {
        Self::ALL.into_iter().find(|h| h.id() as usize == id)
    }

    pub fn virtual_key(self) -> u16 {
        match self {
            Hotkey::Write => VK_T,
            Hotkey::Read => VK_R,
            Hotkey::CycleLanguage => VK_L,
            Hotkey::Undo => VK_Z,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Hotkey::Write => "Escribir (Ctrl+Alt+T)",
            Hotkey::Read => "Leer (Ctrl+Alt+R)",
            Hotkey::CycleLanguage => "Cambiar idioma (Ctrl+Alt+L)",
            Hotkey::Undo => "Deshacer (Ctrl+Alt+Z)",
        }
    }
}

/// Registra todos los atajos en `hwnd`. Devuelve los que no se pudieron
/// registrar, normalmente porque otra app ya los tiene.
pub fn register_all(hwnd: HWND) -> Vec<Hotkey> {
    // MOD_NOREPEAT: mantener pulsado el atajo no genera WM_HOTKEY repetidos.
    let modifiers = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
    let mut failed = Vec::new();
    for hotkey in Hotkey::ALL {
        // SAFETY: `hwnd` es la ventana de la app, creada por este hilo y viva
        // mientras corre el loop de mensajes.
        let ok = unsafe {
            RegisterHotKey(
                hwnd,
                hotkey.id(),
                modifiers,
                u32::from(hotkey.virtual_key()),
            )
        };
        if ok != 0 {
            log::info!("Atajo registrado: {}", hotkey.label());
        } else {
            let err = std::io::Error::last_os_error();
            log::warn!("No se pudo registrar {}: {err}", hotkey.label());
            failed.push(hotkey);
        }
    }
    failed
}

pub fn unregister_all(hwnd: HWND) {
    for hotkey in Hotkey::ALL {
        // SAFETY: misma ventana que en `register_all`; si un atajo no llegó a
        // registrarse, la llamada simplemente falla sin efectos.
        unsafe { UnregisterHotKey(hwnd, hotkey.id()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_van_y_vuelven() {
        for hotkey in Hotkey::ALL {
            assert_eq!(Hotkey::from_id(hotkey.id() as usize), Some(hotkey));
        }
        assert_eq!(Hotkey::from_id(0), None);
    }
}
