# Puts VB-CABLE, the driver for the noise filter, next to the programs: packaging/cable.ps1 <folder>
# Unchanged and signed by its maker, as VB-Audio's licence asks: https://vb-audio.com/Services/licensing.htm
# A new package means a new name and a new sum here and in src/cable.rs.
param([Parameter(Mandatory)][string]$Folder)
$ErrorActionPreference = 'Stop'
$package = 'VBCABLE_Driver_Pack46'
$sum = 'bc44e8974191a5a2427d6c979e2dab08dbb09925f3f435dfa2f0ba3e45b6eb90'
$file = Join-Path (Resolve-Path $Folder).Path 'VB-CABLE.zip'
$work = Join-Path ([IO.Path]::GetTempPath()) "ogb-cable-$PID"
curl.exe -fsSL --retry 5 -o $file "https://download.vb-audio.com/Download_CABLE/$package.zip"
if ($LASTEXITCODE) { throw 'VB-CABLE could not be downloaded' }
$found = (Get-FileHash $file).Hash.ToLower()
if ($found -ne $sum) { throw "VB-CABLE is not the expected file: $found" }
Expand-Archive $file $work
foreach ($part in Get-ChildItem $work -Recurse -Include *.exe, *.sys, *.cat) {
  $signature = Get-AuthenticodeSignature $part
  if ($signature.Status -ne 'Valid') { throw "$($part.Name) is not signed properly: $($signature.Status)" }
}
Remove-Item $work -Recurse
