//! Núcleo de Mycena: pipeline de traducción, enmascarado, diccionario,
//! trait `Translator` y protocolo IPC.
//!
//! No depende de Win32 para que todo sea testeable en cualquier plataforma.

#![forbid(unsafe_code)]

pub mod ipc;
pub mod lang;
pub mod settings;
