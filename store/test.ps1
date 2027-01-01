# Installs the package built by store.ps1 under a throwaway certificate and checks what only exists inside a
# package: the startup task, the alias the agent hooks call, and where the app keeps its files.
# Needs an elevated shell, because the certificate must be trusted machine-wide. Everything is removed after.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
$msix = (Get-ChildItem target\store\*.msix | Select-Object -First 1).FullName
$kit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\signtool.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
$cert = New-SelfSignedCertificate -Type Custom -Subject 'CN=IslandNotch' -KeyUsage DigitalSignature -CertStoreLocation Cert:\CurrentUser\My `
    -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
$trusted = $null
try {
    $cer = "$env:TEMP\island-test.cer"
    Export-Certificate -Cert $cert -FilePath $cer | Out-Null
    $trusted = Import-Certificate -FilePath $cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople
    $signed = "$env:TEMP\Island-test.msix"
    Copy-Item $msix $signed -Force
    & $kit.FullName sign /fd SHA256 /sha1 $cert.Thumbprint $signed
    if ($LASTEXITCODE) { throw 'signing failed' }
    Add-AppxPackage $signed

    $pkg = Get-AppxPackage IslandNotch
    $state = "$env:LOCALAPPDATA\Packages\$($pkg.PackageFamilyName)\LocalState"
    $alias = "$env:LOCALAPPDATA\Microsoft\WindowsApps\island-notch.exe"
    if (-not (Test-Path $alias)) { throw 'the execution alias is missing' }
    python store\test_hook.py $alias "$state\attese"
    if ($LASTEXITCODE) { throw 'the hook does not work through the alias' }

    Start-Process "shell:AppsFolder\$($pkg.PackageFamilyName)!Island"
    Start-Sleep 20
    $app = Get-Process Island -ErrorAction SilentlyContinue
    if (-not $app) { Get-Content "$state\crash.log" -ErrorAction SilentlyContinue; throw 'the app did not stay open' }
    Get-ChildItem $state | Select-Object Name, Length
    if (-not (Test-Path "$state\config.json")) { throw 'settings were not written in the package folder' }

    # The notch hides itself from screen captures unless asked not to: start it again so that it can be seen
    $app | Stop-Process -Force
    $app | Wait-Process -Timeout 20
    [IO.File]::WriteAllText("$state\config.json", '{"capturable": true}')
    (New-Object -ComObject Shell.Application).MinimizeAll()
    Start-Process "shell:AppsFolder\$($pkg.PackageFamilyName)!Island"
    Start-Sleep 15
    $app = Get-Process Island -ErrorAction SilentlyContinue
    Add-Type -Namespace Island -Name Win -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern System.IntPtr FindWindow(string c, string t);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(System.IntPtr h);
[DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, out Rect r);
public struct Rect { public int Left, Top, Right, Bottom; }
'@
    # PowerShell would pass $null as an empty title; NullString means "any title"
    $notch = [Island.Win]::FindWindow('IslandNotchView', [NullString]::Value)
    $q = New-Object Island.Win+Rect
    [void][Island.Win]::GetWindowRect($notch, [ref]$q)
    if (-not $app -or -not [Island.Win]::IsWindowVisible($notch) -or $q.Right - $q.Left -lt 200) {
        throw "the notch is not on screen (running=$([bool]$app) window=$notch visible=$([Island.Win]::IsWindowVisible($notch)) width=$($q.Right - $q.Left))"
    }
    "notch window at $($q.Left),$($q.Top), $($q.Right - $q.Left) x $($q.Bottom - $q.Top)"

    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $shot = New-Object Drawing.Bitmap $b.Width, $b.Height
    [Drawing.Graphics]::FromImage($shot).CopyFromScreen(0, 0, 0, 0, $shot.Size)
    $shot.Save("$PWD\target\store\running.png")
    $app | Stop-Process -Force
    'the package works'
}
finally {
    Get-AppxPackage IslandNotch | Remove-AppxPackage
    if ($trusted) { Remove-Item "Cert:\LocalMachine\TrustedPeople\$($trusted.Thumbprint)" -Force }
    Remove-Item "Cert:\CurrentUser\My\$($cert.Thumbprint)" -Force
}
