//! Portapapeles con Win32 directo: guardar y restaurar todo su contenido, y
//! escribir texto que no quede en el historial de Win+V ni se suba a la nube.

use std::time::Duration;
use std::{io, ptr, slice, thread};

use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::System::Ole::{
    CF_BITMAP, CF_DSPBITMAP, CF_DSPENHMETAFILE, CF_DSPMETAFILEPICT, CF_ENHMETAFILE, CF_GDIOBJFIRST,
    CF_GDIOBJLAST, CF_METAFILEPICT, CF_OWNERDISPLAY, CF_PALETTE, CF_PRIVATEFIRST, CF_PRIVATELAST,
    CF_UNICODETEXT,
};
use windows_sys::w;

/// Contador global que Windows incrementa con cada cambio del portapapeles.
/// Sirve para saber si una app ya procesó nuestro Ctrl+C, o si alguien copió
/// algo mientras esperábamos.
pub fn sequence() -> u32 {
    // SAFETY: solo lee un contador; no requiere abrir el portapapeles.
    unsafe { GetClipboardSequenceNumber() }
}

/// Contenido completo del portapapeles, copiado a memoria propia.
pub struct Snapshot {
    formats: Vec<(u32, Vec<u8>)>,
}

/// Portapapeles abierto. Solo un hilo del sistema puede tenerlo abierto a la
/// vez, así que se cierra al soltar el guard.
pub struct Clipboard(());

impl Clipboard {
    /// Abre el portapapeles a nombre de `owner`. Si otra app lo tiene abierto
    /// (por ejemplo, la que está terminando de procesar un Ctrl+C), reintenta
    /// durante unos 300 ms.
    pub fn open(owner: HWND) -> io::Result<Clipboard> {
        for _ in 0..30 {
            // SAFETY: `owner` es la ventana de la app; el portapapeles queda
            // asociado a este hilo hasta CloseClipboard (en Drop).
            if unsafe { OpenClipboard(owner) } != 0 {
                return Ok(Clipboard(()));
            }
            thread::sleep(Duration::from_millis(10));
        }
        Err(io::Error::last_os_error())
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut formats = Vec::new();
        let mut format = 0;
        loop {
            // SAFETY: el portapapeles está abierto por este hilo (existe `self`).
            format = unsafe { EnumClipboardFormats(format) };
            if format == 0 {
                break;
            }
            if !is_copyable(format) {
                continue;
            }
            // SAFETY: igual que arriba. El handle sigue siendo del portapapeles;
            // solo lo leemos.
            let handle = unsafe { GetClipboardData(format) };
            if let Some(bytes) = read_global(handle) {
                formats.push((format, bytes));
            }
        }
        Snapshot { formats }
    }

    pub fn restore(&self, snapshot: &Snapshot) {
        self.empty();
        for (format, bytes) in &snapshot.formats {
            if let Err(err) = self.set_bytes(*format, bytes) {
                log::warn!("No se pudo restaurar el formato {format}: {err}");
            }
        }
        self.mark_private();
    }

    /// Texto Unicode del portapapeles, si lo hay.
    pub fn text(&self) -> Option<String> {
        // SAFETY: portapapeles abierto por este hilo; NULL si no hay texto.
        let handle = unsafe { GetClipboardData(u32::from(CF_UNICODETEXT)) };
        let bytes = read_global(handle)?;
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .take_while(|&unit| unit != 0)
            .collect();
        Some(String::from_utf16_lossy(&units))
    }

    /// Reemplaza el contenido por `text`, marcado como privado.
    pub fn set_text(&self, text: &str) -> io::Result<()> {
        self.empty();
        let bytes: Vec<u8> = text
            .encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        self.set_bytes(u32::from(CF_UNICODETEXT), &bytes)?;
        self.mark_private();
        Ok(())
    }

    fn empty(&self) {
        // SAFETY: portapapeles abierto por este hilo con nuestra ventana como dueña.
        unsafe { EmptyClipboard() };
    }

    fn set_bytes(&self, format: u32, bytes: &[u8]) -> io::Result<()> {
        // SAFETY: se reserva un bloque movible del tamaño pedido (mínimo 1 byte);
        // se copia con el bloque bloqueado y, si SetClipboardData lo acepta, el
        // sistema pasa a ser su dueño. Si no, lo liberamos nosotros.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1));
            if memory.is_null() {
                return Err(io::Error::last_os_error());
            }
            let target = GlobalLock(memory).cast::<u8>();
            if target.is_null() {
                GlobalFree(memory);
                return Err(io::Error::last_os_error());
            }
            ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
            GlobalUnlock(memory);
            if SetClipboardData(format, memory).is_null() {
                let err = io::Error::last_os_error();
                GlobalFree(memory);
                return Err(err);
            }
        }
        Ok(())
    }

    /// Agrega los formatos que Windows documenta para que el contenido no
    /// entre al historial de Win+V, no se sincronice a la nube y los
    /// monitores de portapapeles lo ignoren.
    fn mark_private(&self) {
        for name in [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("CanIncludeInClipboardHistory"),
            w!("CanUploadToCloudClipboard"),
        ] {
            // SAFETY: nombre UTF-16 estático; devuelve 0 si falla.
            let format = unsafe { RegisterClipboardFormatW(name) };
            if format != 0 {
                // Un DWORD 0 = "no": no incluir en historial, no subir a la nube.
                let _ = self.set_bytes(format, &0u32.to_le_bytes());
            }
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: este hilo abrió el portapapeles al crear `self`.
        unsafe { CloseClipboard() };
    }
}

/// Formatos cuyo dato es un bloque HGLOBAL que se puede copiar byte a byte.
/// Los que son handles GDI (bitmaps, metafiles, paletas) o privados de una app
/// no; al restaurar CF_DIB, Windows vuelve a sintetizar CF_BITMAP solo.
fn is_copyable(format: u32) -> bool {
    let gdi_or_private = [
        (CF_PRIVATEFIRST, CF_PRIVATELAST),
        (CF_GDIOBJFIRST, CF_GDIOBJLAST),
    ]
    .iter()
    .any(|&(first, last)| (u32::from(first)..=u32::from(last)).contains(&format));
    let handle_formats = [
        CF_BITMAP,
        CF_METAFILEPICT,
        CF_PALETTE,
        CF_ENHMETAFILE,
        CF_OWNERDISPLAY,
        CF_DSPBITMAP,
        CF_DSPMETAFILEPICT,
        CF_DSPENHMETAFILE,
    ];
    !gdi_or_private && !handle_formats.iter().any(|&f| u32::from(f) == format)
}

/// Copia el contenido de un bloque HGLOBAL del portapapeles.
fn read_global(handle: HANDLE) -> Option<Vec<u8>> {
    if handle.is_null() {
        return None;
    }
    // SAFETY: `handle` viene de GetClipboardData para un formato HGLOBAL y sigue
    // siendo válido mientras el portapapeles esté abierto. Se lee con el bloque
    // bloqueado y exactamente `size` bytes.
    unsafe {
        let size = GlobalSize(handle);
        if size == 0 {
            return None;
        }
        let data = GlobalLock(handle).cast::<u8>();
        if data.is_null() {
            return None;
        }
        let bytes = slice::from_raw_parts(data, size).to_vec();
        GlobalUnlock(handle);
        Some(bytes)
    }
}
