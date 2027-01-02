# Makes the Microsoft Store package from a Lumen.exe that is already built.
# The Store signs it. The names are the ones in Partner Center, under Product identity; they are public.
param(
  [Parameter(Mandatory)][string]$Exe,
  [string]$Name = 'HarisankarS.LumenDock',
  [string]$Publisher = 'CN=4DED773C-EDAB-4CA8-8DA4-A1DC1540FCA5',
  [string]$PublisherDisplayName = 'Harisankar S',
  [string]$DisplayName = 'Lumen Dock',
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
$kit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" | Sort-Object FullName | Select-Object -Last 1
if (-not $kit) { throw 'The Windows SDK is needed for makeappx.exe and makepri.exe' }
$pri = Join-Path $kit.DirectoryName 'makepri.exe'

# The Store does not take versions that start with 0, so Lumen 0.3.8 is 1.3.8.0 there.
$v = [version](Get-Item $Exe).VersionInfo.ProductVersion
$version = "$($v.Major + 1).$($v.Minor).$($v.Build).0"

New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$dir = Join-Path $Out 'files'
if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
New-Item -ItemType Directory $dir | Out-Null
Copy-Item $Exe (Join-Path $dir 'Lumen.exe')
Copy-Item (Join-Path $PSScriptRoot 'Assets') $dir -Recurse
foreach ($f in 'LICENSE', 'NOTICE.md', 'CREDITS.txt') { Copy-Item (Join-Path $PSScriptRoot "..\$f") $dir }

$text = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'AppxManifest.xml'))
$fill = @{ Name = $Name; Publisher = $Publisher; PublisherDisplayName = $PublisherDisplayName; DisplayName = $DisplayName; Version = $version }
foreach ($k in $fill.Keys) { $text = $text.Replace("{$k}", [Security.SecurityElement]::Escape($fill[$k])) }
[IO.File]::WriteAllText((Join-Path $dir 'AppxManifest.xml'), $text)

$conf = Join-Path $Out 'priconfig.xml'
& $pri createconfig /cf $conf /dq en-US /o | Out-Null
if ($LASTEXITCODE) { throw 'makepri createconfig' }
# One package for everything: without this the larger pictures go to a file of their own.
$x = [xml](Get-Content $conf -Raw)
$x.resources.RemoveChild($x.resources.packaging) | Out-Null
$x.Save($conf)
& $pri new /pr $dir /cf $conf /mn (Join-Path $dir 'AppxManifest.xml') /of (Join-Path $dir 'resources.pri') /o | Out-Null
if ($LASTEXITCODE) { throw 'makepri new' }
$msix = Join-Path $Out "Lumen_${version}_x64.msix"
& $kit.FullName pack /d $dir /p $msix /o | Select-Object -Last 3
if ($LASTEXITCODE) { throw 'makeappx' }
Get-Item $msix | Select-Object Name, Length
