//! Configuración del usuario (`%APPDATA%\Mycena\config.toml`).
//!
//! Por ahora son dos claves, así que se lee un subconjunto mínimo de TOML
//! (`clave = "valor"`) sin agregar un parser como dependencia. Lo que no se
//! entiende se ignora y se usa el valor por defecto: un archivo editado a mano
//! con errores nunca impide que Mycena arranque.

use crate::lang;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Par para el modo escribir (Ctrl+Alt+T).
    pub write_pair: String,
    /// Par para el modo leer (Ctrl+Alt+R).
    pub read_pair: String,
    /// Panel lateral junto a Discord con traducción automática.
    pub live_panel: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            write_pair: "es-en".into(),
            read_pair: "en-es".into(),
            live_panel: true,
        }
    }
}

impl Settings {
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim().trim_matches('"');
            let pair = lang::is_valid_pair(value).then(|| value.to_owned());
            match key.trim() {
                "write_pair" => settings.write_pair = pair.unwrap_or(settings.write_pair),
                "read_pair" => settings.read_pair = pair.unwrap_or(settings.read_pair),
                "live_panel" => match value {
                    "true" => settings.live_panel = true,
                    "false" => settings.live_panel = false,
                    _ => {}
                },
                _ => {}
            }
        }
        settings
    }

    pub fn to_toml(&self) -> String {
        format!(
            "# Configuración de Mycena. Se puede cambiar desde el menú de la bandeja.\n\
             # Pares de idiomas: origen-destino, por ejemplo \"es-en\" = español a inglés.\n\
             write_pair = \"{}\"\n\
             read_pair = \"{}\"\n\
             # Panel lateral junto a Discord (true/false).\n\
             live_panel = {}\n",
            self.write_pair, self.read_pair, self.live_panel
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        let settings = Settings {
            write_pair: "es-fr".into(),
            read_pair: "fr-es".into(),
            live_panel: false,
        };
        assert_eq!(Settings::parse(&settings.to_toml()), settings);
    }

    #[test]
    fn ignora_basura_y_valores_invalidos() {
        let text = "write_pair = \"../x\"\nbasura\n# read_pair = \"fr-es\"\nread_pair=pt-es\n";
        let settings = Settings::parse(text);
        assert_eq!(settings.write_pair, "es-en");
        assert_eq!(settings.read_pair, "pt-es");
    }
}
