# Mycena

[![CI](https://github.com/miguelacaceresrios/Mycena/actions/workflows/ci.yml/badge.svg)](https://github.com/miguelacaceresrios/Mycena/actions/workflows/ci.yml)

**Traductor de chat para Windows, ligero y offline.**
Escribe en tu idioma, envía en el de ellos. Lee lo que te escriben sin salir del chat.

> 🚧 En desarrollo. Las funciones marcadas en el roadmap aún no están listas.

---

## ¿Qué es?

Mycena vive en la bandeja del sistema y funciona con atajos de teclado en cualquier
app: Discord, WhatsApp Web, Telegram, juegos, el navegador. No es un bot ni un mod
de Discord; no toca ninguna app, solo trabaja con el texto que tú le das.

El nombre viene de *Mycena*, un género de hongos que forma parte de la red de
micelio por la que se comunican los bosques. Algunas especies brillan en la oscuridad.

## Cómo se usa

| Atajo | Acción |
| --- | --- |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>T</kbd> | **Escribir**: traduce lo que escribiste en el chat y lo reemplaza. No envía nada: tú decides cuándo pulsar <kbd>Enter</kbd>. |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>R</kbd> | **Leer**: traduce el texto seleccionado y lo muestra en una ventanita flotante, sin quitarle el foco al chat. |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>L</kbd> | Cambia el idioma destino. El actual se ve al pasar el mouse por el ícono de la bandeja. |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Z</kbd> | Deshace la última traducción y devuelve tu texto original. |

En la ventanita de **Leer**, un clic alterna entre la traducción y el original;
<kbd>Esc</kbd> o un clic afuera la cierran.

Los atajos se pueden cambiar en `config.toml`. Windows trata <kbd>AltGr</kbd> como
<kbd>Ctrl</kbd> + <kbd>Alt</kbd>: si tu teclado usa <kbd>AltGr</kbd> + alguna de esas
letras para escribir un carácter (por ejemplo `ż` en el teclado polaco), cambia ese atajo.

## Características

- **Offline por defecto.** Traduce con modelos pequeños que corren en tu CPU.
  Tus chats no salen de tu PC.
- **Ligera.** Diseñada para no notarse: casi cero RAM y CPU cuando no la usas.
  El motor de traducción solo se carga cuando lo necesitas.
- **Respeta Discord.** Menciones, canales, emojis, links, código y spoilers
  se conservan intactos.
- **Tu propio diccionario.** Define cómo se traducen tus frases, tu slang y los
  nombres de tu gente en `frases.toml`.
- **Responde en su idioma.** Después de leer un mensaje en ruso, tu respuesta se
  traduce a ruso automáticamente.
- **Paquetes de idiomas bajo demanda.** Descargas solo los idiomas que usas.
- **Respaldos sin sorpresas.** Si no tienes un idioma, Mycena te ofrece
  descargarlo, abrirlo en el navegador o usar un traductor en la nube
  (solo si tú lo configuraste).

## Privacidad

- Mycena **no guarda** lo que traduces. El historial vive solo en memoria y
  desaparece al cerrar la app.
- **Nunca** envía texto a internet por su cuenta. La traducción en la nube es
  opcional, viene desactivada y solo se usa cuando tú la eliges.
- Usa atajos registrados con la API estándar de Windows (`RegisterHotKey`).
  **No** instala hooks de teclado ni lee lo que escribes fuera de los atajos.
- Las API keys opcionales se guardan cifradas con DPAPI, atadas a tu usuario de Windows.

Como usa el portapapeles y simula teclas, algún antivirus podría marcarla por
heurística. El código está abierto y los binarios se compilan en GitHub Actions
para que puedas verificar exactamente qué hace.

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

- `mycena.exe`: bandeja, atajos y overlay. Siempre activa, mínima.
- `mycena-engine.exe`: el motor de traducción. Se abre al traducir y se cierra
  solo cuando dejas de usarlo.

## Rendimiento

| Métrica | Valor |
| --- | --- |
| Tamaño de `mycena.exe` | por medir |
| RAM en reposo | por medir |
| RAM traduciendo | por medir |
| Latencia por frase | por medir |

## Instalación

> Aún no hay una versión publicada. Cuando la haya, estará en
> [Releases](https://github.com/miguelacaceresrios/Mycena/releases/latest).

Mycena es portable: sin instalador, sin permisos de administrador y sin nada extra
que instalar. Solo necesitas Windows 10 u 11 de 64 bits.

1. Descarga `Mycena-<versión>-windows-x64.zip` desde la
   [última versión](https://github.com/miguelacaceresrios/Mycena/releases/latest).
2. Descomprímelo en una carpeta tuya, por ejemplo `%LOCALAPPDATA%\Programs\Mycena`.
3. Abre `mycena.exe`. Su ícono aparece en la bandeja del sistema, junto al reloj.
4. Clic derecho en el ícono → **Paquetes de idiomas** y descarga los que vayas a usar.
5. Opcional: clic derecho → **Iniciar con Windows**.

Listo: escribe un mensaje en español en cualquier chat y pulsa
<kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>T</kbd>.

### Aviso "Windows protegió su PC"

Los binarios aún no están firmados con un certificado de código, así que SmartScreen
puede mostrar ese aviso la primera vez. Pulsa **Más información → Ejecutar de todas
formas**. Si prefieres verificar el archivo antes, compara su hash con el de
`SHA256SUMS.txt`, publicado junto a cada versión:

```powershell
Get-FileHash .\Mycena-<versión>-windows-x64.zip
```

### Actualizar y desinstalar

- **Actualizar**: cierra Mycena desde la bandeja (**Salir**) y reemplaza los `.exe`
  por los de la nueva versión. Tu configuración y tus paquetes de idiomas se conservan.
- **Desinstalar**: desactiva **Iniciar con Windows** si lo activaste, sal de Mycena y
  borra su carpeta. Para no dejar rastro, borra también `%APPDATA%\Mycena` y
  `%LOCALAPPDATA%\Mycena`.

### Compilar desde el código

Requisitos:

- [Rust](https://rustup.rs) estable con el toolchain MSVC (el que `rustup` instala
  por defecto en Windows).
- [Build Tools de Visual Studio](https://visualstudio.microsoft.com/visual-cpp-build-tools/)
  con la carga **Desarrollo para el escritorio con C++**, que aporta el enlazador.

```powershell
git clone https://github.com/miguelacaceresrios/Mycena.git
cd Mycena
cargo build --release
```

Los binarios quedan en `target\release\`. Durante el desarrollo, `cargo run -p mycena`
abre la app con una consola donde se ven los logs.

## Configuración

La configuración vive en `%APPDATA%\Mycena\` y se abre desde el menú de la bandeja:

- `config.toml`: atajos, idiomas, motor, perfiles por app.
- `frases.toml`: tu diccionario personal.

Los paquetes de idiomas se guardan en `%LOCALAPPDATA%\Mycena\models\`.

## Roadmap

- [ ] Bandeja y atajos globales
- [ ] Modo escribir y modo leer
- [ ] Enmascarado para Discord y diccionario propio
- [ ] Overlay nativo
- [ ] Motores en la nube opcionales (DeepL, Claude)
- [ ] Motor offline y paquetes de idiomas
- [ ] Detección de idioma, pivote por inglés y respaldos
- [ ] Responder en el idioma del último mensaje
- [ ] Perfiles por app, deshacer e historial
- [ ] Inicio con Windows, DPI y tema claro/oscuro
- [ ] Releases automáticos con checksums

## Créditos

Los modelos de traducción usados por Mycena y sus licencias se listarán aquí
y en la pantalla "Acerca de" de la app.

## Licencia

MIT OR Apache-2.0
