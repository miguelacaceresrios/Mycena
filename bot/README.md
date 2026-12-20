# Bot de Discord de Mycena

Traduce desde Discord en el móvil, el PC o la web, sin instalar nada. Usa el mismo
motor offline que la app de PC: el texto no se envía a servicios de traducción
externos.

| En Discord | Qué hace |
| --- | --- |
| `/traducir` | Traduce un texto al idioma que elijas. |
| Clic derecho (o mantener pulsado) en un mensaje → **Apps → Traducir** | Lo traduce a tu idioma de Discord. |

Solo ve la respuesta quien pidió la traducción. El bot no lee ni guarda los demás
mensajes del servidor.

## Instalación (la hace una vez quien administra el servidor)

Tardas unos 30 minutos. Necesitas:

- Permiso de administrador en el servidor de Discord.
- Una tarjeta para verificar la cuenta de Oracle Cloud. No se cobra nada.

### 1. Crear el bot en Discord

1. Entra en el [Developer Portal](https://discord.com/developers/applications) y
   pulsa **New Application**. Llámala `Mycena`.
2. En **Bot**, pulsa **Reset Token** y copia el token. Es la contraseña del bot:
   no la compartas ni la subas a GitHub.
3. En **Installation**, marca los scopes `applications.commands` y `bot`, sin
   permisos extra. Abre el enlace de instalación y elige tu servidor.

### 2. Conseguir un servidor gratis

[Oracle Cloud Always Free](https://www.oracle.com/cloud/free/) da una máquina
virtual gratis para siempre, con memoria de sobra para los modelos.

1. Crea la cuenta.
2. **Create a VM instance**. En la forma, elige **Ampere (VM.Standard.A1.Flex)**
   con 2 OCPU y 12 GB de RAM, y como sistema **Ubuntu**.
3. Conéctate por SSH con la clave que te da Oracle.
4. Instala Docker:

```bash
curl -fsSL https://get.docker.com | sudo sh
```

### 3. Arrancar el bot

```bash
git clone https://github.com/miguelacaceresrios/Mycena.git
cd Mycena
sudo docker build -f bot/Dockerfile -t mycena-bot .
```

La primera compilación tarda unos 20–30 minutos. La imagen final ocupa unos 425 MB
(el bot más los paquetes de español ↔ inglés).

Guarda el token en un archivo que solo tú puedas leer y arranca el bot:

```bash
echo "DISCORD_TOKEN=pega-aquí-el-token" > ~/mycena-bot.env
chmod 600 ~/mycena-bot.env
sudo docker run -d --name mycena-bot --restart unless-stopped \
    --env-file ~/mycena-bot.env mycena-bot
```

Comprueba que conectó:

```bash
sudo docker logs mycena-bot
# Idiomas: Inglés → Español, Español → Inglés
# Conectado como Mycena
```

Los comandos pueden tardar unos minutos en aparecer en Discord la primera vez.

## Más idiomas

Por defecto trae español ↔ inglés. Para añadir otros, indica los pares al compilar,
por ejemplo portugués:

```bash
sudo docker build -f bot/Dockerfile -t mycena-bot \
    --build-arg PAIRS="es-en en-es pt-es es-pt" .
sudo docker rm -f mycena-bot   # y vuelve a ejecutar el docker run de arriba
```

Cada par es un modelo [OPUS-MT](https://huggingface.co/Helsinki-NLP) y ocupa unos
80 MB de disco y unos 130 MB de RAM cuando se usa.

## Actualizar

```bash
cd Mycena && git pull
sudo docker build -f bot/Dockerfile -t mycena-bot .
sudo docker rm -f mycena-bot   # y vuelve a ejecutar el docker run de arriba
```
