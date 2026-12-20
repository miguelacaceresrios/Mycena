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
$g.Clear([System.Drawing.Color]::FromArgb(255, 22, 17, 32)) # #161120, fondo del ícono

$font = New-Object System.Drawing.Font 'Segoe UI Semibold', 132, ([System.Drawing.FontStyle]::Regular), ([System.Drawing.GraphicsUnit]::Pixel)
$text = 'Mycena'
$fmt = [System.Drawing.StringFormat]::GenericTypographic
$textSize = $g.MeasureString($text, $font, [int]::MaxValue, $fmt)

# Ícono + espacio + nombre, centrados como un solo bloque.
$iconSize = 170; $gap = 48
$total = $iconSize + $gap + $textSize.Width
$x = ($W - $total) / 2

$icon = [System.Drawing.Image]::FromFile($iconPath)
$g.DrawImage($icon, [float]$x, [float](($H - $iconSize) / 2), [float]$iconSize, [float]$iconSize)
$icon.Dispose()

$brush = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 236, 228, 255)) # #ECE4FF
$g.DrawString($text, $font, $brush, [float]($x + $iconSize + $gap), [float](($H - $textSize.Height) / 2), $fmt)

$g.Dispose()
$bmp.Save($outPath, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
Write-Output "Banner generado: $outPath"
