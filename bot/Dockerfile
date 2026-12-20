# Imagen del bot de Discord de Mycena (Linux x86_64 o ARM64).
#
#   docker build -f bot/Dockerfile -t mycena-bot .
#   docker build -f bot/Dockerfile -t mycena-bot --build-arg PAIRS="es-en en-es pt-es es-pt" .
#
# Ver bot/README.md para el despliegue completo.

# 1. Compilar el bot (incluye CTranslate2, por eso hace falta cmake).
FROM rust:1-bookworm AS build
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p mycena-bot

# 2. Generar los paquetes de idiomas desde OPUS-MT (Hugging Face) en int8.
#    Torch solo se usa aquí; no llega a la imagen final.
FROM python:3.12-slim AS models
ARG PAIRS="es-en en-es"
# Versiones fijas: las probadas con tools/convert-opus-mt.ps1. Con otras,
# transformers puede intentar leer los pesos antiguos (.bin) en vez de
# safetensors, y torch los rechaza por seguridad.
RUN pip install --no-cache-dir torch==2.15.0 --index-url https://download.pytorch.org/whl/cpu \
    && pip install --no-cache-dir ctranslate2==4.9.2 transformers==5.26.0 \
        sentencepiece==0.2.3 safetensors==0.8.0 huggingface_hub==2.6.0
RUN for pair in $PAIRS; do \
        ct2-transformers-converter --model "Helsinki-NLP/opus-mt-$pair" \
            --output_dir "/models/$pair" --quantization int8 \
            --copy_files source.spm target.spm || exit 1; \
    done

# 3. Imagen final: el binario y los modelos, sin compiladores ni Python.
FROM debian:bookworm-slim
COPY --from=build /src/target/release/mycena-bot /usr/local/bin/mycena-bot
COPY --from=models /models /models
ENV MYCENA_MODELS=/models
# Sin privilegios: el bot no necesita escribir en disco.
USER 65534:65534
CMD ["mycena-bot"]
