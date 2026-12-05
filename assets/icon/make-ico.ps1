<#
.SYNOPSIS
    Genera mycena.ico (y la fuente normalizada mycena.png) a partir de un PNG.

.DESCRIPTION
    Recorta el margen transparente, centra la imagen en un cuadrado y crea un .ico
    con los tamaños que usa Windows: 16/20/24/32 px para la bandeja según el
    escalado (100/125/150/200 %) y 40-64 px para el Explorador.
    Los tamaños de la bandeja van como bitmap (máxima compatibilidad) y el resto
    como PNG (ocupan mucho menos).

    El .ico se incrusta en mycena.exe, así que cada tamaño suma peso. 256 px queda
    fuera a propósito: con esta imagen pesa ~115 KiB y solo lo usa la vista
    "iconos extra grandes" del Explorador.

    No requiere herramientas externas: solo System.Drawing de Windows.

.EXAMPLE
    .\assets\icon\make-ico.ps1 -Source C:\ruta\a\logo-original.png
    .\assets\icon\make-ico.ps1          # regenera el .ico desde mycena.png
#>
param(
    [string]$Source = (Join-Path $PSScriptRoot 'mycena.png')
)

$ErrorActionPreference = 'Stop'

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;

public static class IcoMaker
{
    public static void Make(string src, string pngOut, string icoOut, int[] sizes, int pngFrom)
    {
        // Se lee a memoria para no bloquear el archivo: src puede ser el mismo pngOut.
        using (Bitmap source = new Bitmap(new MemoryStream(File.ReadAllBytes(src))))
        using (Bitmap square = Square(source))
        {
            using (Bitmap normalized = Scale(square, 512))
            {
                normalized.Save(pngOut, ImageFormat.Png);
            }
            byte[][] images = new byte[sizes.Length][];
            for (int i = 0; i < sizes.Length; i++)
            {
                using (Bitmap scaled = Scale(square, sizes[i]))
                {
                    images[i] = sizes[i] >= pngFrom ? Png(scaled) : Dib(scaled);
                }
            }
            WriteIco(icoOut, sizes, images);
        }
    }

    // Recorta el borde transparente y centra lo visible en un lienzo cuadrado.
    static Bitmap Square(Bitmap bmp)
    {
        int stride;
        byte[] px = Pixels(bmp, out stride);
        int minX = bmp.Width, minY = bmp.Height, maxX = -1, maxY = -1;
        for (int y = 0; y < bmp.Height; y++)
        {
            for (int x = 0; x < bmp.Width; x++)
            {
                if (px[y * stride + x * 4 + 3] > 32)
                {
                    minX = Math.Min(minX, x); maxX = Math.Max(maxX, x);
                    minY = Math.Min(minY, y); maxY = Math.Max(maxY, y);
                }
            }
        }
        if (maxX < 0) throw new InvalidOperationException("La imagen es completamente transparente.");

        Rectangle box = Rectangle.FromLTRB(minX, minY, maxX + 1, maxY + 1);
        int side = Math.Max(box.Width, box.Height);
        Bitmap canvas = new Bitmap(side, side, PixelFormat.Format32bppArgb);
        using (Graphics g = Graphics.FromImage(canvas))
        {
            g.Clear(Color.Transparent);
            Rectangle dest = new Rectangle((side - box.Width) / 2, (side - box.Height) / 2, box.Width, box.Height);
            g.DrawImage(bmp, dest, box, GraphicsUnit.Pixel);
        }
        return canvas;
    }

    static Bitmap Scale(Bitmap src, int size)
    {
        Bitmap dst = new Bitmap(size, size, PixelFormat.Format32bppArgb);
        using (Graphics g = Graphics.FromImage(dst))
        using (ImageAttributes attr = new ImageAttributes())
        {
            g.CompositingMode = CompositingMode.SourceCopy;
            g.InterpolationMode = InterpolationMode.HighQualityBicubic;
            g.PixelOffsetMode = PixelOffsetMode.HighQuality;
            attr.SetWrapMode(WrapMode.TileFlipXY);
            g.DrawImage(src, new Rectangle(0, 0, size, size), 0, 0, src.Width, src.Height, GraphicsUnit.Pixel, attr);
        }
        return dst;
    }

    static byte[] Pixels(Bitmap bmp, out int stride)
    {
        BitmapData data = bmp.LockBits(new Rectangle(0, 0, bmp.Width, bmp.Height),
            ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        stride = data.Stride;
        byte[] px = new byte[stride * bmp.Height];
        Marshal.Copy(data.Scan0, px, 0, px.Length);
        bmp.UnlockBits(data);
        return px;
    }

    static byte[] Png(Bitmap bmp)
    {
        using (MemoryStream ms = new MemoryStream())
        {
            bmp.Save(ms, ImageFormat.Png);
            return ms.ToArray();
        }
    }

    // Entrada de ícono clásica: BITMAPINFOHEADER + píxeles BGRA de abajo hacia
    // arriba + máscara AND de 1 bit (1 = transparente). La altura va duplicada
    // porque cuenta ambas capas.
    static byte[] Dib(Bitmap bmp)
    {
        int size = bmp.Width;
        int stride;
        byte[] px = Pixels(bmp, out stride);
        int maskStride = (size + 31) / 32 * 4;
        using (MemoryStream ms = new MemoryStream())
        using (BinaryWriter w = new BinaryWriter(ms))
        {
            w.Write(40); w.Write(size); w.Write(size * 2);
            w.Write((short)1); w.Write((short)32);
            w.Write(0); w.Write(size * size * 4 + maskStride * size);
            w.Write(0); w.Write(0); w.Write(0); w.Write(0);
            for (int y = size - 1; y >= 0; y--)
            {
                w.Write(px, y * stride, size * 4);
            }
            for (int y = size - 1; y >= 0; y--)
            {
                byte[] row = new byte[maskStride];
                for (int x = 0; x < size; x++)
                {
                    if (px[y * stride + x * 4 + 3] == 0) row[x / 8] |= (byte)(0x80 >> (x % 8));
                }
                w.Write(row);
            }
            return ms.ToArray();
        }
    }

    static void WriteIco(string path, int[] sizes, byte[][] images)
    {
        using (BinaryWriter w = new BinaryWriter(File.Create(path)))
        {
            w.Write((short)0); w.Write((short)1); w.Write((short)sizes.Length);
            int offset = 6 + 16 * sizes.Length;
            for (int i = 0; i < sizes.Length; i++)
            {
                byte dim = (byte)(sizes[i] >= 256 ? 0 : sizes[i]); // 0 significa 256
                w.Write(dim); w.Write(dim);
                w.Write((byte)0); w.Write((byte)0);
                w.Write((short)1); w.Write((short)32);
                w.Write(images[i].Length); w.Write(offset);
                offset += images[i].Length;
            }
            foreach (byte[] image in images) w.Write(image);
        }
    }
}
'@

$png = Join-Path $PSScriptRoot 'mycena.png'
$ico = Join-Path $PSScriptRoot 'mycena.ico'
[IcoMaker]::Make((Resolve-Path $Source).Path, $png, $ico, @(16, 20, 24, 32, 40, 48, 64), 40)

'{0} ({1:N1} KiB)' -f $ico, ((Get-Item $ico).Length / 1KB)
