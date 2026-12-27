param(
    [switch]$Sign
)

$ErrorActionPreference = "Stop"

$Root = Resolve-Path "$PSScriptRoot\..\.."
$Exe = Join-Path $Root "target\release\kroma-rs.exe"
$Stage = Join-Path $Root "target\msix-stage"
$Out = Join-Path $Root "target\kroma-2.0.0-x64.msix"
$Manifest = Join-Path $PSScriptRoot "AppxManifest.xml"
$IconSrc = Join-Path $Root "assets\kroma.png"

if (-not (Test-Path $Exe)) {
    Write-Host "Release binary not found. Building..."
    Push-Location $Root
    cargo build --release --offline
    Pop-Location
}

$MakeAppx = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin" -Filter "makeappx.exe" -Recurse -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -like "*\x64\makeappx.exe" } |
    Sort-Object FullName -Descending |
    Select-Object -First 1 -ExpandProperty FullName

if (-not $MakeAppx) {
    throw "makeappx.exe (Windows SDK x64) not found."
}

if (Test-Path $Stage) {
    Remove-Item $Stage -Recurse -Force
}
New-Item -ItemType Directory -Path "$Stage\Assets" -Force | Out-Null

Copy-Item $Exe (Join-Path $Stage "kroma.exe")
Copy-Item $Manifest (Join-Path $Stage "AppxManifest.xml")
Copy-Item (Join-Path $Root "assets") (Join-Path $Stage "assets") -Recurse

Add-Type -AssemblyName System.Drawing
$srcImg = [System.Drawing.Image]::FromFile($IconSrc)
function Save-ResizedPng([string]$dest, [int]$w, [int]$h) {
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.Clear([System.Drawing.Color]::Transparent)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $size = [Math]::Min($w, $h)
    $x = [int](($w - $size) / 2)
    $y = [int](($h - $size) / 2)
    $g.DrawImage($srcImg, $x, $y, $size, $size)
    $g.Dispose()
    $bmp.Save($dest, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}

Save-ResizedPng (Join-Path $Stage "Assets\StoreLogo.png") 50 50
Save-ResizedPng (Join-Path $Stage "Assets\Square44x44Logo.png") 44 44
Save-ResizedPng (Join-Path $Stage "Assets\Square150x150Logo.png") 150 150
Save-ResizedPng (Join-Path $Stage "Assets\Wide310x150Logo.png") 310 150
$srcImg.Dispose()

if (Test-Path $Out) {
    Remove-Item $Out -Force
}

& $MakeAppx pack /d $Stage /p $Out /o
if ($LASTEXITCODE -ne 0) {
    throw "makeappx pack failed with exit code $LASTEXITCODE"
}

Write-Host "MSIX created: $Out"

if ($Sign) {
    $SignTool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin" -Filter "signtool.exe" -Recurse -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -like "*\x64\signtool.exe" } |
        Sort-Object FullName -Descending |
        Select-Object -First 1 -ExpandProperty FullName
    if (-not $SignTool) {
        throw "signtool.exe not found."
    }

    $cert = Get-ChildItem Cert:\CurrentUser\My |
        Where-Object { $_.Subject -eq "CN=munchii" } |
        Select-Object -First 1

    if (-not $cert) {
        $cert = New-SelfSignedCertificate `
            -Type Custom `
            -Subject "CN=munchii" `
            -KeyUsage DigitalSignature `
            -FriendlyName "kroma dev cert" `
            -CertStoreLocation "Cert:\CurrentUser\My" `
            -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")
    }

    $pfx = Join-Path $Root "target\kroma-dev.pfx"
    $cer = Join-Path $Root "target\kroma-dev.cer"
    $pw = ConvertTo-SecureString -String "kroma-dev" -Force -AsPlainText
    Export-PfxCertificate -Cert $cert -FilePath $pfx -Password $pw | Out-Null
    Export-Certificate -Cert $cert -FilePath $cer | Out-Null

    & $SignTool sign /fd SHA256 /a /f $pfx /p "kroma-dev" $Out
    if ($LASTEXITCODE -ne 0) {
        throw "signtool sign failed with exit code $LASTEXITCODE"
    }
    Write-Host "Signed MSIX with self-signed cert: $cer"
    Write-Host "Note: to install locally, trust $cer in LocalMachine\TrustedPeople or CurrentUser\TrustedPeople."
}
