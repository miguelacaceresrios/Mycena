//! Cadenas UTF-16 para las APIs `W` de Win32.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

/// Convierte a UTF-16 terminado en NUL, para parámetros `PCWSTR`.
pub fn to_wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

/// Copia `s` en un buffer fijo (como `szTip`), truncando si no cabe y dejando
/// siempre el NUL final.
pub fn copy_to(dst: &mut [u16], s: &str) {
    let max = dst.len() - 1;
    let mut len = 0;
    for (slot, unit) in dst[..max].iter_mut().zip(s.encode_utf16()) {
        *slot = unit;
        len += 1;
    }
    dst[len] = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_wide_termina_en_nul() {
        assert_eq!(to_wide("ñ"), [0xF1, 0]);
    }

    #[test]
    fn copy_to_trunca_y_deja_nul() {
        let mut buf = [0xFFFFu16; 4];
        copy_to(&mut buf, "hola mundo");
        assert_eq!(buf, [b'h'.into(), b'o'.into(), b'l'.into(), 0]);

        let mut buf = [0xFFFFu16; 4];
        copy_to(&mut buf, "");
        assert_eq!(buf[0], 0);
    }
}
