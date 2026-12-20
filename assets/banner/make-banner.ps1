# Genera assets/banner/banner.png, el banner del README en GitHub: el ícono y
# el nombre centrados sobre fondo plano, con la paleta del ícono.
# Uso: powershell -ExecutionPolicy Bypass -File assets\banner\make-banner.ps1

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$iconPath = Join-Path $root 'assets\icon\mycena.png'
$outPath = Join-Path $PSScriptRoot 'banner.png'

# Lienzo a 2x para pantallas HiDPI (GitHub lo escala).
$W = 1600; $H = 400
$bmp = New-Object System.Drawing.Bitmap $W, $H
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = 'AntiAlias'
$g.InterpolationMode = 'HighQualityBicubic'
$g.TextRenderingHint = 'AntiAliasGridFit'
$g.Clear([System.Drawing.Color]::FromArgb(255, 23, 18, 13)) # #17120D, fondo del ícono

$font = New-Object System.Drawing.Font 'Segoe UI Semibold', 120, ([System.Drawing.FontStyle]::Regular), ([System.Drawing.GraphicsUnit]::Pixel)
$small = New-Object System.Drawing.Font 'Segoe UI', 38, ([System.Drawing.FontStyle]::Regular), ([System.Drawing.GraphicsUnit]::Pixel)
$fmt = [System.Drawing.StringFormat]::GenericTypographic
$title = 'Mycena'
# Sin acentos literales: PowerShell 5.1 lee los .ps1 sin BOM como ANSI.
$tagline = "Traduce tus chats de Discord sin salir de ellos"
$titleSize = $g.MeasureString($title, $font, [int]::MaxValue, $fmt)
$tagSize = $g.MeasureString($tagline, $small, [int]::MaxValue, $fmt)

# Bloque: icono a la izquierda; nombre y lema apilados a la derecha.
$iconSize = 200; $gap = 56; $lineGap = 18
$textW = [Math]::Max($titleSize.Width, $tagSize.Width)
$textH = $titleSize.Height + $lineGap + $tagSize.Height
$x = ($W - ($iconSize + $gap + $textW)) / 2
$tx = $x + $iconSize + $gap
$ty = ($H - $textH) / 2

$icon = [System.Drawing.Image]::FromFile($iconPath)
$g.DrawImage($icon, [float]$x, [float](($H - $iconSize) / 2), [float]$iconSize, [float]$iconSize)
$icon.Dispose()

$text = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 255, 243, 228)) # #FFF3E4
$accent = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 255, 178, 90)) # #FFB25A
$g.DrawString($title, $font, $text, [float]$tx, [float]$ty, $fmt)
$g.DrawString($tagline, $small, $accent, [float]$tx, [float]($ty + $titleSize.Height + $lineGap), $fmt)

$g.Dispose()
$bmp.Save($outPath, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
Write-Output "Banner generado: $outPath"
