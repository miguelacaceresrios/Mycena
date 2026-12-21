//! Protocolo entre `mycena.exe` y `mycena-engine.exe`.
//!
//! Viaja por los pipes anónimos de stdin/stdout del motor: un proceso hijo que
//! solo `mycena.exe` puede hablar, sin nombre que otro programa pueda ocupar.
//!
//! Formato (todo little-endian):
//! - Petición:  `campo(par) campo(texto)`; el par puede ser `auto-<destino>`
//!   para que el motor detecte el idioma de origen.
//! - Respuesta: `tag:u8 campo(texto)` (y `campo(origen)` antes del texto en
//!   las traducciones automáticas)
//!
//! donde `campo` es `largo:u32` seguido de esos bytes en UTF-8.

use std::io::{self, ErrorKind, Read, Write};

/// Tope por campo. Un chat no pasa de unos KB; algo mayor es un error de
/// protocolo y no vale la pena reservar memoria para él.
pub const MAX_FIELD: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Par de idiomas, como `es-en`. Ver [`crate::lang::is_valid_pair`].
    pub pair: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Translated(String),
    /// No está instalado el paquete de idioma de este par.
    MissingModel(String),
    /// Error del motor; el mensaje es para el log y el usuario, nunca incluye
    /// el texto traducido.
    Failed(String),
    /// Traducción automática: idioma detectado (`en`, `pt`...) y traducción.
    Detected {
        from: String,
        text: String,
    },
    /// Traducción automática sin nada que hacer: el texto ya está en el idioma
    /// de destino o es demasiado corto o ambiguo para detectarlo ("ok", "lol").
    Skipped,
}

/// Prefijo de los pares automáticos: `auto-es` = "detecta y traduce a español".
pub const AUTO_PREFIX: &str = "auto-";

impl Request {
    pub fn write_to(&self, w: &mut impl Write) -> io::Result<()> {
        write_field(w, &self.pair)?;
        write_field(w, &self.text)?;
        w.flush()
    }

    /// `None` si el otro lado cerró el pipe entre mensajes (cierre limpio).
    pub fn read_from(r: &mut impl Read) -> io::Result<Option<Self>> {
        let Some(pair) = read_field_or_eof(r)? else {
            return Ok(None);
        };
        let text = read_field(r)?;
        Ok(Some(Self { pair, text }))
    }
}

impl Response {
    const TRANSLATED: u8 = 0;
    const MISSING_MODEL: u8 = 1;
    const FAILED: u8 = 2;
    const DETECTED: u8 = 3;
    const SKIPPED: u8 = 4;

    pub fn write_to(&self, w: &mut impl Write) -> io::Result<()> {
        let (tag, field) = match self {
            Response::Translated(text) => (Self::TRANSLATED, text.as_str()),
            Response::MissingModel(pair) => (Self::MISSING_MODEL, pair.as_str()),
            Response::Failed(message) => (Self::FAILED, message.as_str()),
            Response::Detected { from, text } => {
                w.write_all(&[Self::DETECTED])?;
                write_field(w, from)?;
                (Self::DETECTED, text.as_str())
            }
            Response::Skipped => (Self::SKIPPED, ""),
        };
        if tag != Self::DETECTED {
            w.write_all(&[tag])?;
        }
        write_field(w, field)?;
        w.flush()
    }

    pub fn read_from(r: &mut impl Read) -> io::Result<Self> {
        let mut tag = [0u8; 1];
        r.read_exact(&mut tag)?;
        if tag[0] == Self::DETECTED {
            let from = read_field(r)?;
            let text = read_field(r)?;
            return Ok(Response::Detected { from, text });
        }
        let field = read_field(r)?;
        match tag[0] {
            Self::TRANSLATED => Ok(Response::Translated(field)),
            Self::MISSING_MODEL => Ok(Response::MissingModel(field)),
            Self::FAILED => Ok(Response::Failed(field)),
            Self::SKIPPED => Ok(Response::Skipped),
            other => Err(invalid(format!("tipo de respuesta desconocido: {other}"))),
        }
    }
}

fn write_field(w: &mut impl Write, field: &str) -> io::Result<()> {
    let len = u32::try_from(field.len())
        .ok()
        .filter(|&len| len as usize <= MAX_FIELD)
        .ok_or_else(|| invalid("campo demasiado largo"))?;
    w.write_all(&len.to_le_bytes())?;
    w.write_all(field.as_bytes())
}

fn read_field(r: &mut impl Read) -> io::Result<String> {
    read_field_or_eof(r)?.ok_or_else(|| ErrorKind::UnexpectedEof.into())
}

/// Como `read_field`, pero un EOF antes del primer byte es `None`: así se
/// distingue "no hay más mensajes" de "el mensaje llegó cortado".
fn read_field_or_eof(r: &mut impl Read) -> io::Result<Option<String>> {
    let mut len = [0u8; 4];
    let mut got = 0;
    while got < len.len() {
        match r.read(&mut len[got..]) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(n) => got += n,
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FIELD {
        return Err(invalid("campo demasiado largo"));
    }
    let mut bytes = vec![0u8; len];
    r.read_exact(&mut bytes)?;
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| invalid("texto que no es UTF-8"))
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peticion_ida_y_vuelta() {
        let request = Request {
            pair: "es-en".into(),
            text: "hola 😄 ñandú\r\nqué tal".into(),
        };
        let mut buf = Vec::new();
        request.write_to(&mut buf).unwrap();
        request.write_to(&mut buf).unwrap();

        let mut r = buf.as_slice();
        assert_eq!(Request::read_from(&mut r).unwrap(), Some(request.clone()));
        assert_eq!(Request::read_from(&mut r).unwrap(), Some(request));
        // Sin bytes restantes: cierre limpio.
        assert_eq!(Request::read_from(&mut r).unwrap(), None);
    }

    #[test]
    fn respuestas_ida_y_vuelta() {
        for response in [
            Response::Translated("Hello".into()),
            Response::MissingModel("en-ru".into()),
            Response::Failed("sin memoria".into()),
            Response::Translated(String::new()),
            Response::Detected {
                from: "en".into(),
                text: "Hola".into(),
            },
            Response::Skipped,
        ] {
            let mut buf = Vec::new();
            response.write_to(&mut buf).unwrap();
            assert_eq!(Response::read_from(&mut buf.as_slice()).unwrap(), response);
        }
    }

    #[test]
    fn mensaje_cortado_es_error_no_cierre() {
        let mut buf = Vec::new();
        Request {
            pair: "es-en".into(),
            text: "hola".into(),
        }
        .write_to(&mut buf)
        .unwrap();
        for cut in 1..buf.len() {
            let err = Request::read_from(&mut &buf[..cut]).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::UnexpectedEof, "corte en {cut}");
        }
    }

    #[test]
    fn rechaza_largos_absurdos_sin_reservar_memoria() {
        let mut buf = (u32::MAX).to_le_bytes().to_vec();
        buf.extend_from_slice(b"x");
        let err = Request::read_from(&mut buf.as_slice()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
    }

    #[test]
    fn rechaza_tag_desconocido() {
        let buf = [9u8, 0, 0, 0, 0];
        let err = Response::read_from(&mut buf.as_slice()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
    }
}
