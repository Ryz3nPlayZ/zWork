# CI only: installs the released zWork, leaves it running with its helpers,
# updates it with the installer just built (scripts/pack-msix.ps1) the way the
# app does, and checks that every file is new and zWork starts again.
$ErrorActionPreference = "Stop"
if (-not $env:CI) { throw "this installs zWork; run it on CI only" }
Set-Location (Resolve-Path (Join-Path $PSScriptRoot ".."))
$dir = "$env:LOCALAPPDATA\zWork"

function Save-Screen($name) {
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($bmp).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  New-Item -ItemType Directory -Force dist | Out-Null
  $bmp.Save("$PWD\dist\$name.png")
}
function Install-With($setup, [string[]]$options) {
  $p = Start-Process $setup -ArgumentList $options -PassThru
  $null = $p.Handle # without this, ExitCode stays empty
  if (-not $p.WaitForExit(240000)) { Save-Screen "update-stuck"; throw "the installer waits for someone: $setup $options" }
  if ($p.ExitCode -ne 0) { Save-Screen "update-failed"; throw "the installer failed ($($p.ExitCode)): $setup $options" }
}
function Wait-Backend($what) {
  foreach ($i in 1..60) {
    if ((Get-Process zwork -ErrorAction SilentlyContinue) -and
        (Get-Process zwork-backend -ErrorAction SilentlyContinue) -and
        (Get-NetTCPConnection -LocalPort 8787 -State Listen -ErrorAction SilentlyContinue)) { return }
    Start-Sleep -Seconds 1
  }
  Save-Screen "update-not-running"
  Get-Content "$HOME\.zwork\backend.log" -ErrorAction SilentlyContinue | Select-Object -Last 30
  throw "$what is not running"
}

# The whole window has to fit above the taskbar: the message box is at its bottom.
function Assert-Fits {
  Add-Type -AssemblyName System.Windows.Forms
  Add-Type -Name Win -Namespace Api -MemberDefinition @"
[StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
"@
  $r = New-Object Api.Win+Rect
  $window = (Get-Process zwork | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1).MainWindowHandle
  if (-not [Api.Win]::GetWindowRect($window, [ref]$r)) { throw "zWork has no window" }
  $area = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
  Write-Host "window $($r.Left),$($r.Top) to $($r.Right),$($r.Bottom); room on screen up to $($area.Right),$($area.Bottom)"
  $edge = 8 # the invisible border Windows adds for resizing
  if ($r.Left -lt -$edge -or $r.Top -lt -$edge -or $r.Right -gt $area.Right + $edge -or $r.Bottom -gt $area.Bottom + $edge) {
    throw "the window doesn't fit on the screen"
  }
}

# The Store package from the step before uses the same port.
Get-AppxPackage zWork.zWork | Remove-AppxPackage
Get-Process zwork, zwork-backend, cua-driver, cua-driver-uia -ErrorAction SilentlyContinue | Stop-Process -Force

$old = "$env:TEMP\zwork-released-setup.exe"
Invoke-WebRequest "https://github.com/Ryz3nPlayZ/zWork/releases/latest/download/zWork-windows-x86_64-setup.exe" -OutFile $old
Install-With $old "/S"
$before = (Get-Item "$dir\zwork.exe").VersionInfo.FileVersion
Start-Process "$dir\zwork.exe"
Wait-Backend "the released zWork ($before)"
Start-Process "$dir\binaries\cua-driver.exe" "serve" -WindowStyle Hidden
# Not cua-driver-uia.exe: Windows only starts that one from Program Files.
Start-Sleep -Seconds 3
Write-Host "running before the update:"
Get-Process zwork, zwork-backend, cua-driver, cua-driver-uia -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "  $($_.Name)" }

# What the updater plugin runs, except /R (it starts zWork afterwards).
$new = (Get-ChildItem app\src-tauri\target\release\bundle\nsis\*_x64-setup.exe | Select-Object -First 1).FullName
Install-With $new "/P", "/UPDATE"

$files = "$PWD\dist\new-files" # not in TEMP: its short name (RUNNER~1) differs from the full paths below
7z x $new "-o$files" -y | Out-Null
$wrong = Get-ChildItem $files -Recurse -File |
  Where-Object { $_.FullName -notmatch '\\\$PLUGINSDIR\\' -and $_.Name -notlike "uninstall.exe*" } |
  ForEach-Object {
    $rel = $_.FullName.Substring($files.Length + 1)
    $got = Get-FileHash -LiteralPath "$dir\$rel" -ErrorAction SilentlyContinue
    if ($got.Hash -ne (Get-FileHash -LiteralPath $_.FullName).Hash) { $rel }
  }
if ($wrong) { throw "not updated: $($wrong -join ', ')" }

$after = (Get-Item "$dir\zwork.exe").VersionInfo.FileVersion
Start-Process "$dir\zwork.exe"
Wait-Backend "zWork after the update"
Start-Sleep -Seconds 15
Save-Screen "updated-screen"
Assert-Fits
Write-Host "updated $before to $after while it was running, and it starts"
