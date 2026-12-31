# Builds the Microsoft Store package: dist\zWork-windows-x64.msix (unsigned; the
# Store signs it). Needs the cua-driver binaries in app\src-tauri\binaries, as
# for a release build.
$ErrorActionPreference = "Stop"
$ROOT = Resolve-Path (Join-Path $PSScriptRoot "..")
Set-Location $ROOT

function Check { if ($LASTEXITCODE -ne 0) { throw "last command failed ($LASTEXITCODE)" } }

cargo build --manifest-path sidecar-rust\Cargo.toml --release; Check
$triple = (rustc -vV | Select-String 'host:').Line.Split(' ')[1]
Copy-Item sidecar-rust\target\release\rwork-backend.exe "app\src-tauri\binaries\zwork-backend-$triple.exe" -Force

# No updater files: the Store does the updating, and this needs no signing key.
$override = Join-Path $env:TEMP "zwork-msix.json"
'{"bundle":{"createUpdaterArtifacts":false}}' | Set-Content $override
Push-Location app
npx tauri build --bundles nsis --config $override; Check
Pop-Location

# Unpack the installer so the package holds exactly what an install would.
$stage = Join-Path $ROOT "dist\msix"
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
$setup = Get-ChildItem app\src-tauri\target\release\bundle\nsis\*_x64-setup.exe | Select-Object -First 1
7z x $setup.FullName "-o$stage" -y | Out-Null; Check
Remove-Item "$stage\`$PLUGINSDIR", "$stage\uninstall.exe*" -Recurse -Force -ErrorAction SilentlyContinue
foreach ($f in "zwork.exe", "zwork-backend.exe", "binaries\cua-driver.exe", "extension\manifest.json", "zWork-Skills") {
  if (-not (Test-Path "$stage\$f")) { throw "missing from the package: $f" }
}

New-Item -ItemType Directory -Force "$stage\Assets" | Out-Null
foreach ($logo in "StoreLogo", "Square44x44Logo", "Square150x150Logo") {
  Copy-Item "app\src-tauri\icons\$logo.png" "$stage\Assets\"
}
$version = (Get-Content app\src-tauri\tauri.conf.json -Raw | ConvertFrom-Json).version
[xml]$manifest = Get-Content app\src-tauri\windows\AppxManifest.xml -Raw
$manifest.Package.Identity.Version = "$version.0"
$manifest.Save("$stage\AppxManifest.xml")

$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" | Sort-Object FullName | Select-Object -Last 1
& $makeappx.FullName pack /d $stage /p dist\zWork-windows-x64.msix /o; Check
