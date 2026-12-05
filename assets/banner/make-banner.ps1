# Genera assets/banner/banner.png, el banner del README en GitHub.
# Uso: powershell -ExecutionPolicy Bypass -File assets\banner\make-banner.ps1
# Solo usa System.Drawing (incluido en Windows); no requiere nada extra.

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$outPath = Join-Path $PSScriptRoot 'banner.png'

# Lienzo a 2x para que se vea nítido en pantallas HiDPI (GitHub lo escala).
$W = 1600; $H = 400
$bmp = New-Object System.Drawing.Bitmap $W, $H
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = 'AntiAlias'
$g.TextRenderingHint = 'AntiAliasGridFit'

# Fondo oscuro con tinte violeta.
$rect = New-Object System.Drawing.Rectangle 0, 0, $W, $H
$bg = New-Object System.Drawing.Drawing2D.LinearGradientBrush $rect,
    ([System.Drawing.Color]::FromArgb(255, 14, 11, 22)),
    ([System.Drawing.Color]::FromArgb(255, 30, 20, 48)), 20.0
$g.FillRectangle($bg, $rect)

# Brillo suave detrás del título.
$path = New-Object System.Drawing.Drawing2D.GraphicsPath
$path.AddEllipse(($W / 2) - 520, ($H / 2) - 170, 1040, 340)
$glow = New-Object System.Drawing.Drawing2D.PathGradientBrush $path
$glow.CenterColor = [System.Drawing.Color]::FromArgb(90, 150, 100, 255)
$glow.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 150, 100, 255))
$g.FillPath($glow, $path)

# Título centrado.
$font = New-Object System.Drawing.Font 'Segoe UI Semibold', 150, ([System.Drawing.FontStyle]::Regular), ([System.Drawing.GraphicsUnit]::Pixel)
$fmt = New-Object System.Drawing.StringFormat
$fmt.Alignment = 'Center'; $fmt.LineAlignment = 'Center'
$textRect = New-Object System.Drawing.RectangleF 0, 0, $W, $H
$brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush $textRect,
    ([System.Drawing.Color]::FromArgb(255, 245, 238, 255)),
    ([System.Drawing.Color]::FromArgb(255, 180, 140, 255)), 0.0
$g.DrawString('Mycena', $font, $brush, $textRect, $fmt)

$g.Dispose()
$bmp.Save($outPath, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
Write-Output "Banner generado: $outPath"
