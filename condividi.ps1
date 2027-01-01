# Prepara lo zip da dare ad altri: niente percorsi personali nell'exe e niente da installare a parte.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$env:CARGO_ENCODED_RUSTFLAGS = @('-Ctarget-feature=+crt-static', "--remap-path-prefix=$PSScriptRoot=notch", "--remap-path-prefix=$env:USERPROFILE=utente") -join [char]0x1f
$ErrorActionPreference = 'Continue'
cargo build --release --target-dir target\condividi
if ($LASTEXITCODE) { exit 1 }
$ErrorActionPreference = 'Stop'
$exe = Join-Path $PSScriptRoot 'target\condividi\release\liquid-notch.exe'
$testo = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($exe))
$largo = ($env:USERNAME.ToCharArray() -join [char]0)
if ($testo.Contains($env:USERNAME) -or $testo.Contains($largo)) { throw "Nell'exe c'e' ancora il nome utente" }
$d = 'target\condividi\LiquidNotch'
if (Test-Path $d) { Remove-Item $d -Recurse -Force }
New-Item -ItemType Directory "$d\Licenses" | Out-Null
Copy-Item $exe "$d\LiquidNotch.exe"
Copy-Item risorse\*-LICENZA.txt "$d\Licenses"
Copy-Item risorse\LEGGIMI.txt "$d\README.txt"
Copy-Item LICENSE "$d\Licenses\LiquidNotch-LICENSE.txt"
$zip = Join-Path ([Environment]::GetFolderPath('Desktop')) 'LiquidNotch.zip'
Compress-Archive $d $zip -Force
"$zip  $((Get-Item $zip).Length / 1MB) MB"
