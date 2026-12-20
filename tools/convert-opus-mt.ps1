# Convierte un modelo OPUS-MT de Hugging Face al formato de CTranslate2 en int8,
# listo para mycena-engine (model.bin + vocabularios + source.spm/target.spm).
#
# Uso:  powershell -ExecutionPolicy Bypass -File tools\convert-opus-mt.ps1 es-en [carpeta-salida]
#
# Requiere Python con: pip install ctranslate2 transformers sentencepiece torch
# (torch CPU basta: --index-url https://download.pytorch.org/whl/cpu).
# Esto solo lo corre quien publica paquetes de idiomas; los usuarios los descargan ya
# convertidos y nunca necesitan Python.

param(
    [Parameter(Mandatory = $true)][string]$Pair,
    [string]$OutDir = ''
)
$ErrorActionPreference = 'Stop'

if ($Pair -notmatch '^[a-z]{2,3}-[a-z]{2,3}$') { throw "Par no valido: '$Pair' (ejemplo: es-en)" }
if (-not $OutDir) { $OutDir = Join-Path $env:LOCALAPPDATA "Mycena\models\$Pair" }

ct2-transformers-converter `
    --model "Helsinki-NLP/opus-mt-$Pair" `
    --output_dir $OutDir `
    --quantization int8 `
    --copy_files source.spm target.spm `
    --force
if ($LASTEXITCODE -ne 0) { throw "Falló la conversión de $Pair" }

Get-ChildItem $OutDir | Format-Table Name, Length -AutoSize
