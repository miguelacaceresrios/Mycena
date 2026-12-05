//! Incrusta los recursos de `mycena.exe` sin `rc.exe` ni crates: se escribe un
//! archivo `.res`, que `link.exe` de MSVC acepta directamente como entrada.
//!
//! - Ícono: `assets/icon/mycena.ico`. Un `.ico` y un recurso de ícono guardan lo
//!   mismo con otra envoltura: cada imagen pasa a ser un `RT_ICON` y el índice
//!   un `RT_GROUP_ICON`, que es lo que se carga con `LoadImageW`.
//! - Versión (`RT_VERSION`): nombre, versión y licencia. Windows lo usa como
//!   nombre de la app en notificaciones y en el Administrador de tareas, y lo
//!   muestra en Propiedades → Detalles.

use std::path::{Path, PathBuf};
use std::{env, fs};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
/// Id del grupo; la app lo carga con `MAKEINTRESOURCE(1)`. Al ser el primer
/// grupo de ícono del exe, también es el ícono que muestra el Explorador.
const ICON_GROUP_ID: u16 = 1;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("../../assets/icon/mycena.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());

    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        println!("cargo:warning=recursos no incrustados: solo se soporta el toolchain MSVC");
        return;
    }

    let mut res = Vec::new();
    // Un .res de 32 bits empieza con una entrada vacía que actúa de firma.
    push_resource(&mut res, 0, 0, 0, &[]);

    let ico = fs::read(&ico_path).unwrap_or_else(|e| panic!("{}: {e}", ico_path.display()));
    push_icon(&mut res, &ico).unwrap_or_else(|e| panic!("{}: {e}", ico_path.display()));
    push_resource(&mut res, RT_VERSION, 1, 0x0030, &version_info());

    let res_path = Path::new(&env::var("OUT_DIR").unwrap()).join("mycena.res");
    fs::write(&res_path, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}

fn push_icon(res: &mut Vec<u8>, ico: &[u8]) -> Result<(), String> {
    let u16_at = |i: usize| ico.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |i: usize| {
        ico.get(i..i + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };

    // ICONDIR: reservado (0), tipo (1 = ícono), cantidad de imágenes.
    if u16_at(0) != Some(0) || u16_at(2) != Some(1) {
        return Err("no es un archivo .ico".into());
    }
    let count = u16_at(4).ok_or("cabecera incompleta")?;

    let mut group = Vec::new();
    group.extend_from_slice(&[0, 0, 1, 0]);
    group.extend_from_slice(&count.to_le_bytes());

    for i in 0..count {
        // ICONDIRENTRY (16 bytes): los primeros 12 se copian tal cual al grupo;
        // los 4 últimos (offset en el archivo) se reemplazan por el id del RT_ICON.
        let entry = 6 + usize::from(i) * 16;
        let header = ico.get(entry..entry + 12).ok_or("índice incompleto")?;
        let size = u32_at(entry + 8).ok_or("índice incompleto")? as usize;
        let offset = u32_at(entry + 12).ok_or("índice incompleto")? as usize;
        let image = ico
            .get(offset..offset + size)
            .ok_or("imagen fuera del archivo")?;

        let id = i + 1;
        push_resource(res, RT_ICON, id, 0x1010, image);
        group.extend_from_slice(header);
        group.extend_from_slice(&id.to_le_bytes());
    }

    push_resource(res, RT_GROUP_ICON, ICON_GROUP_ID, 0x1030, &group);
    Ok(())
}

/// Bloque `VS_VERSIONINFO`, con la versión tomada de `Cargo.toml`.
fn version_info() -> Vec<u8> {
    let part = |name: &str| env::var(name).unwrap().parse::<u32>().unwrap();
    let (major, minor, patch) = (
        part("CARGO_PKG_VERSION_MAJOR"),
        part("CARGO_PKG_VERSION_MINOR"),
        part("CARGO_PKG_VERSION_PATCH"),
    );
    let (ms, ls) = (major << 16 | minor, patch << 16);
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let repository = env::var("CARGO_PKG_REPOSITORY").unwrap();

    // VS_FIXEDFILEINFO: firma, versión de la estructura, versiones de archivo y
    // producto, máscara y flags, SO (VOS_NT_WINDOWS32), tipo (VFT_APP) y fecha.
    let fixed: Vec<u8> = [
        0xFEEF_04BD,
        0x0001_0000,
        ms,
        ls,
        ms,
        ls,
        0x3F,
        0,
        0x0004_0004,
        1,
        0,
        0,
        0,
    ]
    .iter()
    .flat_map(|v: &u32| v.to_le_bytes())
    .collect();

    let strings: Vec<Vec<u8>> = [
        ("FileDescription", "Mycena"),
        ("ProductName", "Mycena"),
        ("FileVersion", &version),
        ("ProductVersion", &version),
        ("OriginalFilename", "mycena.exe"),
        ("InternalName", "mycena"),
        ("LegalCopyright", "Código abierto bajo MIT o Apache-2.0"),
        ("Comments", &repository),
    ]
    .iter()
    .map(|(key, value)| version_node(key, Value::Text(value), &[]))
    .collect();

    // Idioma 0x0C0A (español) y página de códigos 1200 (UTF-16): la clave de la
    // tabla y la entrada "Translation" tienen que coincidir.
    let table = version_node("0C0A04B0", Value::None, &strings);
    let translation = version_node("Translation", Value::Binary(&[0x0A, 0x0C, 0xB0, 0x04]), &[]);
    version_node(
        "VS_VERSION_INFO",
        Value::Binary(&fixed),
        &[
            version_node("StringFileInfo", Value::None, &[table]),
            version_node("VarFileInfo", Value::None, &[translation]),
        ],
    )
}

enum Value<'a> {
    None,
    Binary(&'a [u8]),
    Text(&'a str),
}

/// Todos los bloques de `VS_VERSIONINFO` tienen la misma forma: largo total,
/// largo del valor, tipo (0 binario, 1 texto), clave UTF-16 con NUL, valor e
/// hijos, cada parte alineada a 4 bytes.
fn version_node(key: &str, value: Value, children: &[Vec<u8>]) -> Vec<u8> {
    let mut node = vec![0; 6];
    node.extend(utf16z(key));
    node.resize(node.len().next_multiple_of(4), 0);
    let (value_len, kind) = match value {
        Value::None => (0, 1u16),
        Value::Binary(bytes) => {
            node.extend_from_slice(bytes);
            (bytes.len(), 0)
        }
        Value::Text(text) => {
            let wide = utf16z(text);
            node.extend_from_slice(&wide);
            // En los textos, el largo del valor se cuenta en caracteres UTF-16.
            (wide.len() / 2, 1)
        }
    };
    for child in children {
        node.resize(node.len().next_multiple_of(4), 0);
        node.extend_from_slice(child);
    }
    let len = node.len() as u16;
    node[0..2].copy_from_slice(&len.to_le_bytes());
    node[2..4].copy_from_slice(&(value_len as u16).to_le_bytes());
    node[4..6].copy_from_slice(&kind.to_le_bytes());
    node
}

/// UTF-16 little-endian con NUL final, como bytes.
fn utf16z(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// Agrega una entrada `.res`: cabecera de 32 bytes con tipo y nombre numéricos,
/// seguida de los datos alineados a 4 bytes.
fn push_resource(res: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
    res.extend_from_slice(&(data.len() as u32).to_le_bytes()); // DataSize
    res.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    res.extend_from_slice(&[0xFF, 0xFF]); // tipo numérico...
    res.extend_from_slice(&kind.to_le_bytes());
    res.extend_from_slice(&[0xFF, 0xFF]); // ...y nombre numérico
    res.extend_from_slice(&name.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    res.extend_from_slice(&flags.to_le_bytes()); // MemoryFlags (MOVEABLE | DISCARDABLE...)
    res.extend_from_slice(&0u16.to_le_bytes()); // LanguageId: neutro
    res.extend_from_slice(&0u32.to_le_bytes()); // Version
    res.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    res.extend_from_slice(data);
    res.resize(res.len().next_multiple_of(4), 0);
}
