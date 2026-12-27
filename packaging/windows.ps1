# Builds the Windows installer from finished programs: packaging/windows.ps1 <folder with the programs> <output folder>
param([Parameter(Mandatory)][string]$Programs, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$version = [regex]::Match((Get-Content "$PSScriptRoot/../Cargo.toml" -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
New-Item -ItemType Directory -Force $Out | Out-Null
$Programs = (Resolve-Path $Programs).Path; $Out = (Resolve-Path $Out).Path

$iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
if (-not (Test-Path $iscc)) { choco install innosetup --version 6.7.1 --yes --no-progress | Out-Null }
if (-not (Test-Path $iscc)) { throw 'Inno Setup 6 is missing' }

if (-not (Test-Path "$Programs\VB-CABLE.zip")) { & "$PSScriptRoot/cable.ps1" $Programs }
& $iscc /Qp "/DVersion=$version" "/DPrograms=$Programs" "/DOut=$Out" "/DName=OpenGameBar-v$version-windows-x64-setup" "$PSScriptRoot\windows.iss"
if ($LASTEXITCODE) { throw 'the installer could not be built' }
Get-ChildItem $Out -Filter *-setup.exe | Select-Object Name, Length
