# Draws the pictures of the Store package from lumen.ico.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$b = [IO.File]::ReadAllBytes((Join-Path $PSScriptRoot '..\lumen.ico'))
# The picture of 256 pixels is a PNG inside the icon; its width is written as 0.
$big = $null
for ($i = 0; $i -lt [BitConverter]::ToUInt16($b, 4); $i++) {
  $e = 6 + 16 * $i
  if ($b[$e] -eq 0) { $big = [Drawing.Image]::FromStream((New-Object IO.MemoryStream($b, [BitConverter]::ToInt32($b, $e + 12), [BitConverter]::ToInt32($b, $e + 8)))) }
}
$out = Join-Path $PSScriptRoot 'Assets'
New-Item -ItemType Directory -Force $out | Out-Null
function New-Picture($name, $w, $h, $part) {
  $w = [int]$w; $h = [int]$h; $n = [int]([Math]::Min($w, $h) * $part)
  $c = New-Object Drawing.Bitmap $w, $h
  $g = [Drawing.Graphics]::FromImage($c)
  $g.InterpolationMode = 'HighQualityBicubic'; $g.PixelOffsetMode = 'HighQuality'
  $g.DrawImage($big, [int](($w - $n) / 2), [int](($h - $n) / 2), $n, $n)
  $g.Dispose(); $c.Save((Join-Path $out $name), 'Png'); $c.Dispose()
}
foreach ($s in 100, 200) {
  $k = $s / 100
  New-Picture "StoreLogo.scale-$s.png" (50 * $k) (50 * $k) 1
  New-Picture "Square44x44Logo.scale-$s.png" (44 * $k) (44 * $k) 1
  New-Picture "Square150x150Logo.scale-$s.png" (150 * $k) (150 * $k) 0.6
  New-Picture "Wide310x150Logo.scale-$s.png" (310 * $k) (150 * $k) 0.6
}
foreach ($t in 16, 24, 32, 48, 256) {
  foreach ($form in '', '_altform-unplated', '_altform-lightunplated') { New-Picture "Square44x44Logo.targetsize-$t$form.png" $t $t 1 }
}
