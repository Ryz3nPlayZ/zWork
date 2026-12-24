# CI only: signs a copy of the package with a throwaway certificate, installs it,
# starts it and checks the app and its backend stay up.
$ErrorActionPreference = "Stop"
if (-not $env:CI) { throw "this adds a trusted certificate; run it on CI only" }
Set-Location (Resolve-Path (Join-Path $PSScriptRoot ".."))

$publisher = ([xml](Get-Content app\src-tauri\windows\AppxManifest.xml -Raw)).Package.Identity.Publisher
$cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject $publisher -CertStoreLocation Cert:\CurrentUser\My
Export-Certificate -Cert $cert -FilePath "$env:TEMP\zwork-test.cer" | Out-Null
Import-Certificate -FilePath "$env:TEMP\zwork-test.cer" -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
$copy = "$env:TEMP\zwork-test.msix"
Copy-Item dist\zWork-windows-x64.msix $copy -Force
$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\signtool.exe" | Sort-Object FullName | Select-Object -Last 1
& $signtool.FullName sign /fd SHA256 /sha1 $cert.Thumbprint $copy
if ($LASTEXITCODE -ne 0) { throw "signing failed" }

Add-AppxPackage $copy
$pkg = Get-AppxPackage zWork.zWork
if (-not $pkg) { throw "not installed" }
Write-Host "installed $($pkg.PackageFullName)"
Start-Process "shell:AppsFolder\$($pkg.PackageFamilyName)!App"
Start-Sleep -Seconds 45

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
[System.Drawing.Graphics]::FromImage($bmp).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
$bmp.Save("$PWD\dist\msix-screen.png")

Get-Content "$HOME\.zwork\backend.log" -ErrorAction SilentlyContinue | Select-Object -Last 30
if (-not (Get-Process zwork -ErrorAction SilentlyContinue)) { throw "zWork is not running" }
if (-not (Get-Process zwork-backend -ErrorAction SilentlyContinue)) { throw "the backend is not running" }
if (-not (Test-Path "$HOME\.zwork\state")) { throw "data did not go to ~\.zwork" }
Write-Host "zWork and its backend are running"
