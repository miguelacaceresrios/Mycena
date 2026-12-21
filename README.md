![Mycena](assets/banner/mycena-banner.png)

> 🚧 En desarrollo. Aún no hay versión para descargar.

Mycena traduce tus conversaciones de Discord, WhatsApp Web, Telegram o juegos sin
que salgas del chat. Escribes en tu idioma y envías en el de ellos.

Hay dos formas de usarla:

| | 💻 **App para PC** | 📱 **Bot de Discord** |
| --- | --- | --- |
| Dónde | Windows 10 y 11 | Discord en móvil, PC y web |
| Cómo | Panel automático junto a Discord y atajos en cualquier app | Comandos y reacciones en el servidor |
| Privacidad | Traduce en tu PC, sin internet | Traduce en el servidor de tu equipo |

## 💻 App para PC

### Panel junto a Discord

Abre Discord y Mycena aparece sola a su derecha, sin pulsar nada:

- Los mensajes en otro idioma salen traducidos en el panel, con su autor.
- Escribe tu respuesta en la caja de abajo y pulsa <kbd>Enter</kbd>: se traduce al
  idioma de la otra persona y se pega en Discord. Tú decides cuándo enviarla.
- Mensajes seguidos de la misma persona salen juntos en una tarjeta.
- Pliégalo con › a una pestañita en el borde (muestra cuántas traducciones hay) y
  ábrelo con un clic. Al cambiar a otra app se esconde. Apágalo con ✕ o desde el menú.
- Sirve en los dos sentidos: con ⇄ en el menú, quien escribe en inglés ve
  traducidos los mensajes en español.

### Atajos

Para cualquier otra app (WhatsApp Web, Telegram, juegos):

| Atajo | Qué hace |
| --- | --- |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>T</kbd> | Traduce lo que escribiste. No envía nada. |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>R</kbd> | Traduce el texto seleccionado para leerlo. |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>L</kbd> | Cambia el idioma al que traduces. |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Z</kbd> | Deshace la traducción. |

Haz clic en el hongo de la bandeja, junto al reloj, para ver los atajos, invertir los
idiomas con un clic (⇄), pausar los atajos o hacer que Mycena arranque con Windows.

### Instalación

1. Descarga la [última versión](https://github.com/miguelacaceresrios/Mycena/releases/latest).
2. Descomprímela y abre `mycena.exe`.

Nada más: la primera vez descarga sola los idiomas español e inglés (unos 160 MB) y
te avisa cuando esté lista. Si tu Windows está en inglés, arranca traduciendo de
inglés a español; cámbialo con ⇄ en el menú.

Si Windows muestra "Windows protegió su PC", pulsa
**Más información → Ejecutar de todas formas**.

## 📱 Bot de Discord

Para traducir desde el móvil o sin instalar nada.

| En Discord | Qué hace |
| --- | --- |
| `/traducir texto:hola a todos idioma:inglés` | Te muestra la traducción solo a ti. |
| Clic derecho en un mensaje → **Apps → Traducir** | Traduce ese mensaje, solo para ti. |

Lo instala una vez el administrador del servidor: ver [bot/README.md](bot/README.md).

## 🔒 Privacidad

- La app de PC traduce sin internet: tus mensajes no salen de tu computadora.
- El panel lee los mensajes visibles de Discord con la accesibilidad de Windows,
  solo mientras Discord está al frente, y no guarda nada en disco.
- El bot traduce en un servidor que controla tu equipo, sin enviar el texto a
  servicios de traducción externos.
- Ninguno de los dos guarda lo que traduces.

---

[Compilar o colaborar](CONTRIBUTING.md) · Licencia MIT o Apache-2.0
