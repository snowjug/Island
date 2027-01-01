# Builds the Microsoft Store package (MSIX) into target\store. The Store signs it on submission.
# For the Store, pass the values from Partner Center, Product identity:
#   .\store.ps1 -Name <Package/Identity/Name> -Publisher <Package/Identity/Publisher> -PublisherName <PublisherDisplayName>
param(
    [string]$Name = 'IslandNotch',
    [string]$Publisher = 'CN=IslandNotch',
    [string]$PublisherName = 'Atharv Shukla',
    [string]$DisplayName = 'Island Notch'
)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
.\condividi.ps1
if ($LASTEXITCODE) { throw 'the build failed' }

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$d = 'target\store\layout'
if (Test-Path $d) { Remove-Item $d -Recurse -Force }
New-Item -ItemType Directory "$d\Assets" -Force | Out-Null
Copy-Item target\condividi\Island\Island.exe $d
Copy-Item target\condividi\Island\Licenses $d -Recurse
Copy-Item store\Assets\*.png "$d\Assets"

$m = Get-Content store\AppxManifest.xml -Raw
$values = @{ NAME = $Name; PUBLISHER = $Publisher; PUBLISHERNAME = $PublisherName; DISPLAYNAME = $DisplayName; VERSION = "$version.0" }
foreach ($k in $values.Keys) { $m = $m.Replace("@$k@", [Security.SecurityElement]::Escape($values[$k])) }
[IO.File]::WriteAllText("$PWD\$d\AppxManifest.xml", $m)

$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" -ErrorAction SilentlyContinue |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
if (-not $makeappx) { throw 'makeappx.exe not found: install the Windows SDK' }
$out = "target\store\Island-$version.msix"
& $makeappx.FullName pack /o /d $d /p $out
if ($LASTEXITCODE) { throw 'makeappx refused the package' }
$out
