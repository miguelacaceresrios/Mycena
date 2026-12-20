# Dibuja el ícono minimalista de Mycena (assets/icon/mycena.png, 512 px):
# un hongo Mycena plano (sombrero de campana y tallo fino) sobre un cuadrado
# oscuro redondeado. Después, make-ico.ps1 genera el .ico desde ese PNG.
#
# Uso: powershell -ExecutionPolicy Bypass -File assets\icon\draw-icon.ps1
#      powershell -ExecutionPolicy Bypass -File assets\icon\make-ico.ps1

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$S = 512
$bmp = New-Object System.Drawing.Bitmap $S, $S
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = 'AntiAlias'
$g.Clear([System.Drawing.Color]::Transparent)

function New-RoundRect([float]$x, [float]$y, [float]$w, [float]$h, [float]$r) {
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90)
    $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    $p
}

# Paleta (la misma del menú y el banner).
$bg = [System.Drawing.Color]::FromArgb(255, 23, 18, 13)      # #17120D
$cap = [System.Drawing.Color]::FromArgb(255, 255, 178, 90)   # #FFB25A
$stem = [System.Drawing.Color]::FromArgb(255, 255, 243, 228) # #FFF3E4

# Fondo: cuadrado redondeado a sangre (se ve bien en la bandeja clara y oscura).
$g.FillPath((New-Object System.Drawing.SolidBrush $bg), (New-RoundRect 0 0 $S $S 112))

# Tallo: trazo grueso con una curva leve, como las Mycena reales.
$pen = New-Object System.Drawing.Pen $stem, 34
$pen.StartCap = 'Round'; $pen.EndCap = 'Round'
$g.DrawBezier($pen, 256, 250, 262, 320, 244, 370, 252, 420)

# Sombrero: campana (cónica, con el borde abierto hacia abajo).
$capPath = New-Object System.Drawing.Drawing2D.GraphicsPath
$capPath.AddBezier(256, 92, 200, 92, 150, 170, 112, 268)   # lado izquierdo
$capPath.AddBezier(112, 268, 180, 248, 332, 248, 400, 268) # borde inferior
$capPath.AddBezier(400, 268, 362, 170, 312, 92, 256, 92)   # lado derecho
$capPath.CloseFigure()
$g.FillPath((New-Object System.Drawing.SolidBrush $cap), $capPath)

$g.Dispose()
$out = Join-Path $PSScriptRoot 'mycena.png'
$bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
Write-Output "Icono dibujado: $out"
