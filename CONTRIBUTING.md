# Desarrollo de Mycena

Guía para compilar Mycena y entender cómo está hecha. Si solo quieres usarla,
el [README](README.md) es todo lo que necesitas.

## Compilar desde el código

Requisitos:

- [Rust](https://rustup.rs) estable con el toolchain MSVC (el que `rustup` instala
  por defecto en Windows).
- [Build Tools de Visual Studio](https://visualstudio.microsoft.com/visual-cpp-build-tools/)
  con la carga **Desarrollo para el escritorio con C++**, que aporta el enlazador.
- [CMake](https://cmake.org) (`winget install Kitware.CMake`), para compilar el
  motor de traducción offline.

```powershell
git clone https://github.com/miguelacaceresrios/Mycena.git
cd Mycena
cargo build --release
```

Los binarios quedan en `target\release\`. Durante el desarrollo, `cargo run -p mycena`
abre la app con una consola donde se ven los logs. La primera compilación tarda unos
10 minutos porque compila CTranslate2 (C++); después queda en caché.

Si tienes varias versiones de Visual Studio y la más nueva no tiene C++, indícale a
CMake cuál usar, por ejemplo `$env:CMAKE_GENERATOR = "Visual Studio 16 2019"`. Si
cambias de generador, borra antes `target\release\build\*-sys-*`.

### Paquetes de idiomas

El motor busca cada par en `%LOCALAPPDATA%\Mycena\models\<par>\`. La app descarga
`es-en` y `en-es` sola al arrancar (`models.rs`, con WinHTTP) desde la release
`models-v1`, cuyos archivos se llaman `<par>-<archivo>` (`es-en-model.bin`...), y
verifica cada uno con el SHA-256 fijado en el código; `model.bin` se escribe al
final para que un paquete a medias no cuente como instalado. Para publicar un
par nuevo: convertirlo, subir sus 5 archivos a la release y agregar sus huellas
(`sha256sum`) a `models.rs`.

Para generarlos desde los modelos OPUS-MT de Hugging Face:

```powershell
pip install ctranslate2 transformers sentencepiece
pip install torch --index-url https://download.pytorch.org/whl/cpu
.\tools\convert-opus-mt.ps1 es-en
.\tools\convert-opus-mt.ps1 en-es
```

Y para probar un paquete sin la app:

```powershell
.\target\release\mycena-engine.exe es-en "hola, ¿cómo estás?"
```

Antes de abrir un PR, verifica lo mismo que el CI:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

## Cómo funciona

```mermaid
flowchart LR
    A[Atajo] --> B[mycena.exe]
    B --> C[Enmascarar menciones, emojis, links]
    C --> D[Tu diccionario]
    D --> E{¿Paquete instalado?}
    E -->|Sí| F[mycena-engine.exe]
    E -->|Vía inglés| F
    E -->|No| G[Descargar / Navegador / Nube opcional]
    F --> H[Restaurar y pegar u overlay]
```

El workspace tiene cuatro crates:

- `mycena-core`: lógica pura y testeable (sin Win32, sin `unsafe`): trait
  `Translator` y protocolo IPC.
- `mycena` → `mycena.exe`: bandeja, atajos, portapapeles y overlay. Siempre activa
  y mínima.
- `mycena-engine` → `mycena-engine.exe`: el motor de traducción offline
  (CTranslate2 + OPUS-MT en int8). `mycena.exe` lo abre al traducir y le habla por
  los pipes anónimos de su stdin/stdout, así que ningún otro programa puede
  meterse en la conversación. Se cierra solo tras 3 minutos sin uso o cuando se
  cierra `mycena.exe`. También es una librería, que reutiliza el bot.
- `mycena-bot`: bot de Discord para traducir desde el móvil (ver
  [bot/README.md](bot/README.md)). Es el único crate con async (tokio + serenity):
  corre en un servidor y no afecta a la app de bandeja.

El panel junto a Discord (`panel.rs`) se alimenta de `live.rs`: un hilo que, solo
con Discord al frente, lee los mensajes visibles con UI Automation (`discord.rs`,
crate `windows` para COM; hace falta `RawViewCondition`, la vista de control
esconde el contenido), detecta el idioma y traduce con el motor (`auto-<destino>`,
con pivote por inglés). Responder pega en Discord con el portapapeles, igual que
los atajos, y nunca envía. `mycena.exe --probe-discord` imprime un resumen sin
contenido para depurar el lector.

Los atajos usan `RegisterHotKey`: no hay hooks de teclado. Las API keys opcionales
de la nube se guardan cifradas con DPAPI.

## Reglas del proyecto

- `mycena.exe` < 2 MB, < 10 MB de RAM en reposo y 0 % de CPU en reposo.
- En la app de bandeja, nada de async/tokio ni frameworks de UI: Win32 directo con
  `windows-sys`. El bot es la excepción, porque es un programa de servidor aparte.
- Cada dependencia nueva se justifica (qué aporta y cuánto pesa).
- Cada bloque `unsafe` lleva un comentario `// SAFETY:` explicando por qué es correcto.
- Los modelos se descargan en runtime a `%LOCALAPPDATA%\Mycena\models\`; nunca
  se versionan.

## Archivos de la app

- Configuración: `%APPDATA%\Mycena\` (`config.toml`, `frases.toml`).
- Datos: `%LOCALAPPDATA%\Mycena\` (log `mycena.log` y paquetes de idiomas en `models\`).

## Assets

- Ícono: `assets/icon/draw-icon.ps1` dibuja `mycena.png` (sombrero visto desde abajo, laminillas en tonos crema) y `make-ico.ps1` genera `mycena.ico`.
- Menú de la bandeja: paleta crema en las constantes de color de `crates/mycena/src/menu.rs`.
- Banner del README: `assets/banner/make-banner.ps1` regenera `mycena-banner.png`.

## Verificar una descarga

Cada versión publica `SHA256SUMS.txt`. Para comparar:

```powershell
Get-FileHash .\Mycena-<versión>-windows-x64.zip
```

## Rendimiento

| Métrica | Valor |
| --- | --- |
| Tamaño de `mycena.exe` | ~457 KB |
| RAM en reposo | ~3,6 MB privada (20 MB de working set con UI Automation cargada) |
| RAM traduciendo | por medir |
| Latencia por frase | por medir |

## Roadmap

- [x] Bandeja y atajos globales
- [x] Modo escribir y modo leer (con traductor de prueba)
- [x] Motor offline (es↔en)
- [x] Bot de Discord (`/traducir` y menú contextual)
- [x] Descarga automática de español↔inglés la primera vez
- [ ] Overlay nativo
- [ ] Enmascarado para Discord y diccionario propio
- [x] Detección de idioma y pivote por inglés en el motor
- [x] Panel lateral junto a Discord: traducción automática y respuesta con Enter
- [ ] Responder en el idioma del último mensaje
- [ ] Perfiles por app, deshacer e historial
- [ ] Motores en la nube opcionales (DeepL, Claude)
- [ ] Inicio con Windows, DPI y tema claro/oscuro
- [ ] Releases automáticos con checksums

## Créditos

Traducción: modelos [OPUS-MT](https://github.com/Helsinki-NLP/Opus-MT) de la
Universidad de Helsinki (`Helsinki-NLP/opus-mt-es-en` y `opus-mt-en-es`), licencia
CC-BY 4.0, convertidos a CTranslate2 int8. Se listarán también en la pantalla
"Acerca de" de la app.

## Licencia

MIT OR Apache-2.0
