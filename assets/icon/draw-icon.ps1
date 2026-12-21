# Dibuja el ícono de Mycena (assets/icon/mycena.png, 512 px): el sombrero de
# una Mycena visto desde abajo, un círculo crema con las láminas como líneas
# que salen del pie, en el centro. Después, make-ico.ps1 genera el .ico.
#
# Uso: powershell -ExecutionPolicy Bypass -File assets\icon\draw-icon.ps1
#      powershell -ExecutionPolicy Bypass -File assets\icon\make-ico.ps1

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$S = 512; $C = $S / 2
$bmp = New-Object System.Drawing.Bitmap $S, $S
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = 'AntiAlias'
$g.Clear([System.Drawing.Color]::Transparent)

function Color($hex) { [System.Drawing.ColorTranslator]::FromHtml($hex) }

# Paleta crema (la misma del menú).
$capCenter = Color '#FBF6EE'
$capEdge = Color '#E9DAC3'
$gill = Color '#C9AE8B'
$rim = Color '#A88660'
$stem = Color '#C39A70'
$stemLight = Color '#DDBE98'

$R = 236 # radio del sombrero

# Sombrero: degradado radial, más claro en el centro.
$capPath = New-Object System.Drawing.Drawing2D.GraphicsPath
$capPath.AddEllipse($C - $R, $C - $R, 2 * $R, 2 * $R)
$capBrush = New-Object System.Drawing.Drawing2D.PathGradientBrush $capPath
$capBrush.CenterColor = $capCenter
$capBrush.SurroundColors = @($capEdge)
$g.FillPath($capBrush, $capPath)

# Láminas: largas (desde el pie) y cortas (solo cerca del borde), alternadas,
# como en las Mycena reales. Gruesas para no perderse al achicar el ícono.
$n = 44
for ($i = 0; $i -lt $n; $i++) {
    $a = 2 * [Math]::PI * $i / $n
    $long = ($i % 2) -eq 0
    $r0 = if ($long) { 64 } else { 138 }
    $r1 = $R - 12
    $pen = New-Object System.Drawing.Pen $gill, ($(if ($long) { 7 } else { 5 }))
    $pen.StartCap = 'Round'; $pen.EndCap = 'Round'
    $g.DrawLine($pen,
        [float]($C + $r0 * [Math]::Cos($a)), [float]($C + $r0 * [Math]::Sin($a)),
        [float]($C + $r1 * [Math]::Cos($a)), [float]($C + $r1 * [Math]::Sin($a)))
    $pen.Dispose()
}

# Borde: da contorno sobre barras de tareas claras y oscuras.
$rimPen = New-Object System.Drawing.Pen $rim, 14
$g.DrawEllipse($rimPen, $C - $R + 7, $C - $R + 7, 2 * ($R - 7), 2 * ($R - 7))

# Pie, en el centro, con un brillo suave.
$g.FillEllipse((New-Object System.Drawing.SolidBrush $stem), $C - 54, $C - 54, 108, 108)
$g.FillEllipse((New-Object System.Drawing.SolidBrush $stemLight), $C - 40, $C - 44, 62, 62)
$stemPen = New-Object System.Drawing.Pen $rim, 8
$g.DrawEllipse($stemPen, $C - 54, $C - 54, 108, 108)

$g.Dispose()
$out = Join-Path $PSScriptRoot 'mycena.png'
$bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
Write-Output "Icono dibujado: $out"
