//! Bot de Discord de Mycena. Traduce con el mismo motor offline que la app de
//! PC, así que el texto no pasa por servicios de traducción externos.
//!
//! - `/traducir texto idioma [desde]`: traduce un texto.
//! - Clic derecho en un mensaje → Apps → Traducir: lo traduce al idioma con el
//!   que el usuario tiene configurado Discord.
//!
//! Las respuestas son efímeras: solo las ve quien pidió la traducción.
//!
//! Variables de entorno:
//! - `DISCORD_TOKEN`: token del bot (obligatorio).
//! - `MYCENA_MODELS`: carpeta de paquetes de idiomas (por defecto `/models`).

#![forbid(unsafe_code)]

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};

use mycena_core::ipc::Response;
use mycena_core::lang::{self, choose_pair, language_name, locale_language, pair_label};
use mycena_engine::Engine;
use serenity::all::{
    Client, Command, CommandDataOptionValue, CommandInteraction, CommandOptionType, CommandType,
    Context, CreateCommand, CreateCommandOption, EditInteractionResponse, EventHandler,
    GatewayIntents, Interaction, Ready,
};
use serenity::async_trait;

/// Discord corta los mensajes en 2000 caracteres; se deja margen para el encabezado.
const MAX_REPLY: usize = 1900;

/// Nombre del comando de menú contextual (el que aparece en Apps).
const MESSAGE_COMMAND: &str = "Traducir";

struct Handler {
    engine: Arc<Mutex<Engine>>,
    pairs: Vec<String>,
}

#[async_trait]
impl EventHandler for Handler {
    async fn ready(&self, ctx: Context, ready: Ready) {
        eprintln!("Conectado como {}", ready.user.name);
        let commands = vec![
            self.slash_command(),
            CreateCommand::new(MESSAGE_COMMAND).kind(CommandType::Message),
        ];
        if let Err(err) = Command::set_global_commands(&ctx.http, commands).await {
            eprintln!("No se pudieron registrar los comandos: {err}");
        }
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        let Interaction::Command(command) = interaction else {
            return;
        };
        // Primero se responde "pensando…" (solo visible para el usuario):
        // Discord exige respuesta en 3 s y cargar un modelo puede tardar más.
        if let Err(err) = command.defer_ephemeral(&ctx.http).await {
            eprintln!("No se pudo responder a la interacción: {err}");
            return;
        }
        let reply = self.handle(&command).await;
        let edit = EditInteractionResponse::new().content(reply);
        if let Err(err) = command.edit_response(&ctx.http, edit).await {
            eprintln!("No se pudo enviar la traducción: {err}");
        }
    }
}

impl Handler {
    fn slash_command(&self) -> CreateCommand {
        let targets = unique(
            self.pairs
                .iter()
                .filter_map(|p| p.split_once('-').map(|(_, t)| t)),
        );
        let sources = unique(
            self.pairs
                .iter()
                .filter_map(|p| p.split_once('-').map(|(f, _)| f)),
        );

        let mut idioma =
            CreateCommandOption::new(CommandOptionType::String, "idioma", "A qué idioma")
                .required(true);
        for code in &targets {
            idioma = idioma.add_string_choice(language_name(code), code);
        }
        let mut desde = CreateCommandOption::new(
            CommandOptionType::String,
            "desde",
            "Idioma original (si no lo indicas, se adivina)",
        );
        for code in &sources {
            desde = desde.add_string_choice(language_name(code), code);
        }

        CreateCommand::new("traducir")
            .description("Traduce un texto. Solo tú ves la respuesta.")
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "texto",
                    "Lo que quieres traducir",
                )
                .required(true)
                .max_length(1500),
            )
            .add_option(idioma)
            .add_option(desde)
    }

    async fn handle(&self, command: &CommandInteraction) -> String {
        let request = if command.data.name == MESSAGE_COMMAND {
            let Some(message) = command.data.resolved.messages.values().next() else {
                return "No encontré ese mensaje.".into();
            };
            let target = locale_language(&command.locale).to_owned();
            (message.content.clone(), None, target)
        } else {
            let option = |name: &str| {
                command
                    .data
                    .options
                    .iter()
                    .find(|o| o.name == name)
                    .and_then(|o| match &o.value {
                        CommandDataOptionValue::String(s) => Some(s.clone()),
                        _ => None,
                    })
            };
            let (Some(text), Some(target)) = (option("texto"), option("idioma")) else {
                return "Falta el texto o el idioma.".into();
            };
            (text, option("desde"), target)
        };
        let (text, from, target) = request;

        if text.trim().is_empty() {
            return "Ese mensaje no tiene texto para traducir.".into();
        }
        let Some(pair) = choose_pair(&self.pairs, from.as_deref(), &target) else {
            return format!(
                "No hay un paquete de idioma instalado para traducir a {}.",
                language_name(&target)
            );
        };
        let pair = pair.to_owned();

        // La traducción usa la CPU de forma intensiva: va en un hilo aparte
        // para no bloquear el runtime de async.
        let engine = Arc::clone(&self.engine);
        let label = pair_label(&pair);
        let result = tokio::task::spawn_blocking(move || {
            engine
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .translate(&pair, &text)
        })
        .await;

        match result {
            Ok(Response::Translated(text) | Response::Detected { text, .. }) => {
                format!("**{label}**\n{}", truncate(&text, MAX_REPLY))
            }
            // `translate` con un par explícito nunca omite, pero por si acaso.
            Ok(Response::Skipped) => "Ese texto ya está en ese idioma.".into(),
            Ok(Response::MissingModel(pair)) => {
                format!("Falta el paquete de idioma {}.", pair_label(&pair))
            }
            Ok(Response::Failed(err)) => {
                eprintln!("Error del motor: {err}");
                "No se pudo traducir. Inténtalo de nuevo.".into()
            }
            Err(err) => {
                eprintln!("El hilo de traducción falló: {err}");
                "No se pudo traducir. Inténtalo de nuevo.".into()
            }
        }
    }
}

fn unique<'a>(codes: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut codes: Vec<String> = codes.map(str::to_owned).collect();
    codes.sort();
    codes.dedup();
    codes
}

fn truncate(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_owned(),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let Ok(token) = env::var("DISCORD_TOKEN") else {
        eprintln!("Falta la variable de entorno DISCORD_TOKEN con el token del bot.");
        return ExitCode::from(2);
    };
    let models =
        env::var_os("MYCENA_MODELS").map_or_else(|| PathBuf::from("/models"), PathBuf::from);
    let engine = Engine::new(models);
    let pairs = engine.installed_pairs();
    if pairs.is_empty() {
        eprintln!(
            "Aviso: no hay paquetes de idiomas en {}",
            engine.models_dir().display()
        );
    } else {
        let labels: Vec<String> = pairs.iter().map(|p| lang::pair_label(p)).collect();
        eprintln!("Idiomas: {}", labels.join(", "));
    }

    let handler = Handler {
        engine: Arc::new(Mutex::new(engine)),
        pairs,
    };
    // Sin intents privilegiados: los comandos llegan como interacciones, y el
    // de menú contextual ya trae el texto del mensaje elegido. El bot no lee
    // el resto de los mensajes del servidor.
    let client = Client::builder(token, GatewayIntents::empty())
        .event_handler(handler)
        .await;
    let mut client = match client {
        Ok(client) => client,
        Err(err) => {
            eprintln!("No se pudo crear el cliente de Discord: {err}");
            return ExitCode::FAILURE;
        }
    };
    match client.start().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Se perdió la conexión con Discord: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorta_por_caracteres() {
        assert_eq!(truncate("ñandú", 3), "ñan…");
        assert_eq!(truncate("hola", 10), "hola");
    }
}
