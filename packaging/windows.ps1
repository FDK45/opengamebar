# Builds the Windows installer from finished programs: packaging/windows.ps1 <folder with the programs> <output folder>
param([Parameter(Mandatory)][string]$Programs, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$version = [regex]::Match((Get-Content "$PSScriptRoot/../Cargo.toml" -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
New-Item -ItemType Directory -Force $Out | Out-Null
$Programs = (Resolve-Path $Programs).Path; $Out = (Resolve-Path $Out).Path

$iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
if (-not (Test-Path $iscc)) { choco install innosetup --version 6.7.1 --yes --no-progress | Out-Null }
if (-not (Test-Path $iscc)) { throw 'Inno Setup 6 is missing' }

# VB-CABLE, unchanged and signed by its maker. A new package means a new name and a new sum here.
$package = 'VBCABLE_Driver_Pack46'
$sum = 'bc44e8974191a5a2427d6c979e2dab08dbb09925f3f435dfa2f0ba3e45b6eb90'
$work = Join-Path ([IO.Path]::GetTempPath()) "ogb-cable-$PID"
New-Item -ItemType Directory $work | Out-Null
curl.exe -fsSL --retry 5 -o "$work/cable.zip" "https://download.vb-audio.com/Download_CABLE/$package.zip"
if ($LASTEXITCODE) { throw 'VB-CABLE could not be downloaded' }
$found = (Get-FileHash "$work/cable.zip").Hash.ToLower()
Expand-Archive "$work/cable.zip" "$work/cable"
foreach ($file in Get-ChildItem "$work/cable" -Recurse -Include *.exe, *.sys, *.cat) {
  $signature = Get-AuthenticodeSignature $file
  if ($signature.Status -ne 'Valid') { throw "$($file.Name) is not signed properly: $($signature.Status)" }
}
if ($found -ne $sum) { throw "VB-CABLE is not the expected file: $found" }

& $iscc /Qp "/DVersion=$version" "/DPrograms=$Programs" "/DCable=$work\cable" "/DOut=$Out" "/DName=OpenGameBar-v$version-windows-x64-setup" "$PSScriptRoot\windows.iss"
if ($LASTEXITCODE) { throw 'the installer could not be built' }
Get-ChildItem $Out -Filter *-setup.exe | Select-Object Name, Length
