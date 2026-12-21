//! Descarga de los paquetes de idiomas la primera vez.
//!
//! Los modelos no van en el repo ni en el zip (80 MB cada uno): se bajan de
//! una release de GitHub a `%LOCALAPPDATA%\Mycena\models\<par>\`. Cada archivo
//! se verifica con su SHA-256, fijado aquí, antes de usarse: si la descarga
//! se corta o alguien cambia el archivo publicado, se descarta.
//!
//! Usa WinHTTP y BCrypt, que vienen con Windows: no suma dependencias ni peso.
//! `model.bin` se escribe al final, así un paquete a medias nunca cuenta como
//! instalado (ver `settings::installed_pairs`).

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{ptr, thread};

use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider,
    BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData,
    BCryptOpenAlgorithmProvider,
};
use windows_sys::w;

use crate::actions::Window;
use crate::paths;
use crate::settings;
use crate::tray::{self, Notice};

/// Release de GitHub con los modelos convertidos (OPUS-MT, CC-BY 4.0).
const HOST: &str = "github.com";
const BASE: &str = "/miguelacaceresrios/Mycena/releases/download/models-v1";

struct Asset {
    name: &'static str,
    sha256: &'static str,
}

/// Archivos de cada par; `model.bin` va último a propósito.
const PAIRS: [(&str, [Asset; 5]); 2] = [
    (
        "es-en",
        [
            Asset {
                name: "config.json",
                sha256: "72901fbd8abd89fb5cf4a388f26fc681f5c4c58a1e1a88b30b879f107270e7ee",
            },
            Asset {
                name: "shared_vocabulary.json",
                sha256: "5d57da3a8899ca0a45f085eff04c41553d784a981544702996001911b9dd0af1",
            },
            Asset {
                name: "source.spm",
                sha256: "e236ee6d866b635c0142114f8647f39831f9d92534aa2aad75c942f6a78ad0e3",
            },
            Asset {
                name: "target.spm",
                sha256: "4dd547c24816a335e7b0b2e63376a8f1b3cbfc671eda5ab808dd44fdadaa8791",
            },
            Asset {
                name: "model.bin",
                sha256: "44c5adc2c680f27c14c991e5ab7f74f38b41597153f7123bc8f6455f09a3b38b",
            },
        ],
    ),
    (
        "en-es",
        [
            Asset {
                name: "config.json",
                sha256: "72901fbd8abd89fb5cf4a388f26fc681f5c4c58a1e1a88b30b879f107270e7ee",
            },
            Asset {
                name: "shared_vocabulary.json",
                sha256: "5d57da3a8899ca0a45f085eff04c41553d784a981544702996001911b9dd0af1",
            },
            Asset {
                name: "source.spm",
                sha256: "4dd547c24816a335e7b0b2e63376a8f1b3cbfc671eda5ab808dd44fdadaa8791",
            },
            Asset {
                name: "target.spm",
                sha256: "e236ee6d866b635c0142114f8647f39831f9d92534aa2aad75c942f6a78ad0e3",
            },
            Asset {
                name: "model.bin",
                sha256: "30c5c2de08329c61860777fbe471e2dd413f64adbde543b2848b5ac3b5d6f865",
            },
        ],
    ),
];

static RUNNING: AtomicBool = AtomicBool::new(false);

/// Si falta español↔inglés, lo descarga en segundo plano y avisa en la bandeja.
pub fn ensure_defaults(window: Window) {
    let installed = settings::installed_pairs();
    let missing: Vec<_> = PAIRS
        .iter()
        .filter(|(pair, _)| !installed.iter().any(|p| p == pair))
        .collect();
    if missing.is_empty() || RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = thread::Builder::new()
        .name("mycena-descarga".into())
        .spawn(move || {
            // Captura `window` entero (Send), no solo su HWND.
            let window: Window = window;
            tray::notify(
                window.0,
                Notice::Info,
                "Preparando Mycena",
                "Descargando los idiomas español e inglés (unos 160 MB, solo esta vez).",
            );
            let result = missing
                .iter()
                .try_for_each(|(pair, assets)| install(pair, assets));
            RUNNING.store(false, Ordering::SeqCst);
            match result {
                Ok(()) => {
                    log::info!("Idiomas descargados");
                    tray::notify(
                        window.0,
                        Notice::Info,
                        "Mycena está lista",
                        "Abre Discord: el panel aparece solo a la derecha.",
                    );
                }
                Err(err) => {
                    log::warn!("No se pudieron descargar los idiomas: {err}");
                    tray::notify(
                        window.0,
                        Notice::Warning,
                        "No se pudieron descargar los idiomas",
                        "Revisa tu conexión. Mycena lo volverá a intentar al abrirse.",
                    );
                }
            }
        });
    if let Err(err) = spawned {
        RUNNING.store(false, Ordering::SeqCst);
        log::error!("No se pudo crear el hilo de descarga: {err}");
    }
}

fn install(pair: &str, assets: &[Asset]) -> io::Result<()> {
    let dir = paths::models_dir()
        .ok_or_else(|| io::Error::other("sin %LOCALAPPDATA%"))?
        .join(pair);
    fs::create_dir_all(&dir)?;
    for asset in assets {
        let target = dir.join(asset.name);
        if target.is_file() && sha256_file(&target)? == asset.sha256 {
            continue; // ya estaba (descarga anterior interrumpida más adelante)
        }
        let part = dir.join(format!("{}.part", asset.name));
        let path = format!("{BASE}/{pair}-{}", asset.name);
        let digest = download(&path, &part)?;
        if digest != asset.sha256 {
            let _ = fs::remove_file(&part);
            return Err(io::Error::other(format!(
                "{pair}/{}: huella distinta",
                asset.name
            )));
        }
        fs::rename(&part, &target)?;
        log::info!("Descargado {pair}/{}", asset.name);
    }
    Ok(())
}

/// Cierra un handle de WinHTTP al salir del alcance.
struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: handle abierto por WinHTTP y no usado después.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn check(handle: *mut core::ffi::c_void) -> io::Result<Handle> {
    if handle.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(Handle(handle))
    }
}

/// Descarga `https://github.com<path>` en `out` y devuelve su SHA-256 en hex.
/// WinHTTP sigue solo la redirección de GitHub a su CDN (siempre HTTPS).
fn download(path: &str, out: &Path) -> io::Result<String> {
    let host = crate::wstr::to_wide(HOST);
    let path = crate::wstr::to_wide(path);
    // SAFETY: cadenas UTF-16 con NUL que viven durante las llamadas; cada
    // handle se cierra con `Handle` en orden inverso.
    unsafe {
        let session = check(WinHttpOpen(
            w!("Mycena"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            ptr::null(),
            ptr::null(),
            0,
        ))?;
        let connection = check(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
        let request = check(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            path.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        if WinHttpSendRequest(request.0, ptr::null(), 0, ptr::null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, ptr::null_mut()) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut status: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            ptr::from_mut(&mut status).cast(),
            &mut size,
            ptr::null_mut(),
        );
        if status != 200 {
            return Err(io::Error::other(format!("HTTP {status}")));
        }

        let mut file = File::create(out)?;
        let mut hasher = Sha256::new()?;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let mut read = 0u32;
            if WinHttpReadData(
                request.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut read,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            if read == 0 {
                break;
            }
            let chunk = &buf[..read as usize];
            file.write_all(chunk)?;
            hasher.update(chunk)?;
        }
        file.sync_all()?;
        hasher.finish()
    }
}

fn sha256_file(path: &Path) -> io::Result<String> {
    use std::io::Read;
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new()?;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n])?;
    }
    hasher.finish()
}

/// SHA-256 con BCrypt (CNG), el de Windows.
struct Sha256 {
    alg: BCRYPT_ALG_HANDLE,
    hash: BCRYPT_HASH_HANDLE,
}

fn nt(status: i32) -> io::Result<()> {
    if status < 0 {
        Err(io::Error::other(format!("BCrypt 0x{status:08X}")))
    } else {
        Ok(())
    }
}

impl Sha256 {
    fn new() -> io::Result<Self> {
        let mut alg: BCRYPT_ALG_HANDLE = ptr::null_mut();
        let hash: BCRYPT_HASH_HANDLE = ptr::null_mut();
        // SAFETY: punteros de salida locales; el objeto de hash lo reserva
        // BCrypt (búfer nulo y largo 0). Se liberan en Drop.
        unsafe {
            nt(BCryptOpenAlgorithmProvider(
                &mut alg,
                BCRYPT_SHA256_ALGORITHM,
                ptr::null(),
                0,
            ))?;
            let mut me = Self { alg, hash };
            nt(BCryptCreateHash(
                me.alg,
                &mut me.hash,
                ptr::null_mut(),
                0,
                ptr::null(),
                0,
                0,
            ))?;
            Ok(me)
        }
    }

    fn update(&mut self, data: &[u8]) -> io::Result<()> {
        // SAFETY: `data` vive durante la llamada; BCrypt no la modifica.
        nt(unsafe { BCryptHashData(self.hash, data.as_ptr(), data.len() as u32, 0) })
    }

    fn finish(self) -> io::Result<String> {
        let mut out = [0u8; 32];
        // SAFETY: `out` tiene los 32 bytes de un SHA-256.
        nt(unsafe { BCryptFinishHash(self.hash, out.as_mut_ptr(), out.len() as u32, 0) })?;
        Ok(out.iter().map(|b| format!("{b:02x}")).collect())
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        // SAFETY: handles creados en `new`; se destruye el hash antes que el
        // proveedor. Con handles nulos las llamadas fallan sin efectos.
        unsafe {
            if !self.hash.is_null() {
                BCryptDestroyHash(self.hash);
            }
            BCryptCloseAlgorithmProvider(self.alg, 0);
        }
    }
}
