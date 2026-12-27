# Installs, updates and removes the app with the finished installer. Made for the runner:
# it changes the start menu and the autostart of whoever runs it.
param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'Only for the runner; it would install the app on your computer.' }
$env:OPENGAMEBAR_DIR = $null
$env:GALLIUM_DRIVER = 'llvmpipe'
$Setup = (Resolve-Path $Setup).Path
$app = "$env:LOCALAPPDATA\Programs\OpenGameBar"
$link = "$([Environment]::GetFolderPath('Programs'))\OpenGameBar.lnk"
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{6B0F6D3B-5C0E-4E52-9A2D-0C1F4E7B8A35}_is1'
$version = [regex]::Match((Get-Content "$PSScriptRoot/../Cargo.toml" -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
$script:failed = 0
function Test-That($name, [scriptblock]$ok) {
  foreach ($i in 1..100) { if (& $ok) { "ok      $name"; return }; Start-Sleep -Milliseconds 100 }
  "FAILED  $name"; $script:failed++
}
function Invoke-Quiet($program, $more = @()) {
  $process = Start-Process $program -ArgumentList (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') + $more) -PassThru
  $null = $process.Handle # otherwise the exit code is lost
  if (-not $process.WaitForExit(90000)) { $process.Kill(); throw "$program hangs" }
  if ($process.ExitCode) { throw "$program ended with $($process.ExitCode)" }
}
function Get-Target { if (Test-Path $link) { (New-Object -ComObject WScript.Shell).CreateShortcut($link).TargetPath } }
function Get-Autostart { if (Test-Path $run) { (Get-Item $run).GetValue('OpenGameBar') } }
function Get-App { Get-Process opengamebar -ErrorAction SilentlyContinue }

# the switches of the Xbox Game Bar: controller button, recording, recording of games
function Get-XboxBar {
  $all = @(@('Software\Microsoft\GameBar', 'UseNexusForGameBarEnabled'), @('Software\Microsoft\Windows\CurrentVersion\GameDVR', 'AppCaptureEnabled'), @('System\GameConfigStore', 'GameDVR_Enabled'))
  ($all | ForEach-Object { $key = Get-Item "HKCU:\$($_[0])" -ErrorAction SilentlyContinue; "$(if ($key) { $key.GetValue($_[1]) })" }) -join ','
}
New-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\GameDVR' -Force | Out-Null
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\GameDVR' AppCaptureEnabled 1
$xbox = Get-XboxBar; "        Xbox Game Bar before: $xbox"

# the choice for the Xbox Game Bar, which the runner does not have: an entry as if it were there
$fake = 'HKCU:\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages\Microsoft.XboxGamingOverlay_1.0.0.0_x64__8wekyb3d8bbwe'
New-Item $fake -Force | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Win -Name Api -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);'
New-Item -ItemType Directory pictures -Force | Out-Null
foreach ($language in 'de', 'en') {
  $wizard = Start-Process $Setup -ArgumentList '/SP-', "/LANG=$language" -PassThru
  $window = $null
  foreach ($i in 1..100) { $window = Get-Process | Where-Object { $_.ProcessName -like '*-setup.tmp' -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1; if ($window) { break }; Start-Sleep -Milliseconds 100 }
  foreach ($page in 1..2) {
    Start-Sleep 1
    $null = [Win.Api]::SetForegroundWindow($window.MainWindowHandle)
    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = [System.Drawing.Bitmap]::new($screen.Width, $screen.Height)
    [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size)
    $picture.Save("$PWD\pictures\setup-$language-$page.png")
    [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
  }
  $window | Stop-Process -Force; $wizard | Stop-Process -Force -ErrorAction SilentlyContinue
}
Remove-Item $fake -Recurse
Test-That 'looking at the setup installs nothing' { -not (Test-Path "$app\opengamebar.exe") }

Invoke-Quiet $Setup
Test-That 'the programs are there' { (Test-Path "$app\opengamebar.exe") -and (& "$app\ogb.exe" version | ConvertFrom-Json).version -eq $version }
Test-That 'the start menu opens them' { (Get-Target) -eq "$app\opengamebar.exe" }
Test-That 'Windows lists the app' { (Get-ItemProperty $entry).DisplayVersion -eq $version }
Test-That 'it does not start with Windows unasked' { -not (Get-Autostart) }
Test-That 'a quiet installation opens nothing' { -not (Get-App) }
Test-That 'and leaves the Xbox Game Bar alone' { (Get-XboxBar) -eq $xbox }

& "$app\ogb.exe" set party on | Out-Null
# software OpenGL, only there after the build for the tests
$mesa = Join-Path (Split-Path $PSScriptRoot) 'target\debug'
if (Test-Path "$mesa\opengl32.dll") {
  Copy-Item "$mesa\opengl32.dll", "$mesa\libgallium_wgl.dll" $app
  $old = Start-Process "$app\opengamebar.exe" -ArgumentList '--tray' -PassThru -NoNewWindow
  Start-Sleep 4
  Test-That 'the installed app runs' { -not $old.HasExited }
  Invoke-Quiet $Setup @('/TASKS=autostart')
  Test-That 'an update quits it first' { $old.HasExited }
  Test-That 'and starts it again' { @(Get-App).Count -eq 1 }
} else {
  Invoke-Quiet $Setup @('/TASKS=autostart')
}
Test-That 'the settings are still there' { (& "$app\ogb.exe" get party) -match 'true' }
Test-That 'it starts with Windows when asked to' { (Get-Autostart) -eq "`"$app\opengamebar.exe`" --tray" }

# turned off with the switch in the app
Remove-ItemProperty $run OpenGameBar
Invoke-Quiet $Setup
Test-That 'an update does not bring autostart back' { -not (Get-Autostart) }
Set-ItemProperty $run OpenGameBar '"C:\old\opengamebar.exe" --tray'
Invoke-Quiet $Setup
Test-That 'autostart of another folder now uses the installed one' { (Get-Autostart) -eq "`"$app\opengamebar.exe`" --tray" }
Invoke-Quiet $Setup @('/TASKS=xboxoff')
Test-That 'the Xbox Game Bar is off when asked to' { (Get-XboxBar) -eq '0,0,0' }
Invoke-Quiet $Setup
Test-That 'and an update leaves it off' { (Get-XboxBar) -eq '0,0,0' }
# the runner has no Xbox Game Bar: here only that Win+G leads nowhere, and below another package
$links = 'ms-gamebar', 'ms-gamebarservices', 'ms-gamingoverlay' | ForEach-Object { "HKCU:\Software\Classes\$_" }
"        Xbox Game Bar: $((& "$app\ogb.exe" xbox-bar) -join '')"
Invoke-Quiet $Setup @('/TASKS=xboxremove')
Test-That 'without the Xbox Game Bar Win+G does not ask for an app' { @($links | Where-Object { (Get-Item "$_\shell\open\command" -ErrorAction SilentlyContinue).GetValue('') -match 'systray' }).Count -eq 3 }
'mine' | Set-Content "$app\backup.old"; 'left' | Set-Content "$app\ogb.exe.old1"

Start-Sleep 3
Invoke-Quiet "$app\unins000.exe"
Test-That 'removing quits the app' { -not (Get-App) }
Test-That 'and the Xbox Game Bar is as it was before' { (Get-XboxBar) -eq $xbox -and -not (Test-Path $links[0]) -and -not (Test-Path $links[2]) }

# removing a package of this user, with an empty one made here
$package = Join-Path ([IO.Path]::GetTempPath()) "ogb package $PID"; New-Item -ItemType Directory $package | Out-Null
Copy-Item "$PSScriptRoot/../docs/menu.png" "$package\logo.png"
Copy-Item "$env:SystemRoot\System32\systray.exe" "$package\app.exe"
@'
<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10" xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities" IgnorableNamespaces="uap rescap">
  <Identity Name="OpenGameBar.Test" Publisher="CN=Test" Version="1.0.0.0" ProcessorArchitecture="x64" />
  <Properties><DisplayName>Test</DisplayName><PublisherDisplayName>Test</PublisherDisplayName><Logo>logo.png</Logo></Properties>
  <Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0" /></Dependencies>
  <Resources><Resource Language="en-us" /></Resources>
  <Applications><Application Id="App" Executable="app.exe" EntryPoint="Windows.FullTrustApplication"><uap:VisualElements DisplayName="Test" Description="Test" BackgroundColor="transparent" Square150x150Logo="logo.png" Square44x44Logo="logo.png" /></Application></Applications>
  <Capabilities><rescap:Capability Name="runFullTrust" /></Capabilities>
</Package>
'@ | Set-Content "$package\AppxManifest.xml" -Encoding utf8
reg.exe add HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock /v AllowDevelopmentWithoutDevLicense /t REG_DWORD /d 1 /f | Out-Null
$env:OPENGAMEBAR_TEST_PACKAGE = "$(powershell.exe -NoProfile -Command "Add-AppxPackage -Register '$package\AppxManifest.xml'; (Get-AppxPackage OpenGameBar.Test).PackageFamilyName")".Trim()
$removed = cargo test --locked --lib windows_removes_a_package -- --ignored 2>&1 | Out-String
Test-That 'Windows lets the app remove a package' { $removed -match '1 passed' }
if ($removed -notmatch '1 passed') { "package: $env:OPENGAMEBAR_TEST_PACKAGE"; $removed }
Test-That 'and removes programs, start menu, autostart and list entry' {
  -not (Test-Path "$app\opengamebar.exe") -and -not (Test-Path $link) -and -not (Get-Autostart) -and -not (Test-Path $entry)
}
Test-That 'but not the settings or files of others' { (Test-Path "$app\config.json") -and (Test-Path "$app\backup.old") -and -not (Test-Path "$app\ogb.exe.old1") }

# the virtual microphone for the noise filter: no window, one name, and everything gone again
Invoke-Quiet $Setup @('/TASKS=cable')
function Get-Devices { Get-PnpDevice -Class AudioEndpoint -PresentOnly -ErrorAction SilentlyContinue | Where-Object FriendlyName -match 'VB-Audio' | Select-Object -Expand FriendlyName }
"        devices: $((Get-Devices) -join ', ')"
Test-That 'the virtual microphone is there, and nothing one does not need' { @(Get-Devices).Count -ge 2 -and -not (@(Get-Devices) -match '16 ?ch') }
Test-That 'under a name one recognises' { @(Get-Devices) -match '^OpenGameBar Microphone \(VB-Audio' }
& "$app\ogb.exe" set noise_filter on | Out-Null
Test-That 'the filter finds it' { ((& "$app\ogb.exe" check) -join '') -match 'choose \\"OpenGameBar Microphone' }
"        $((& "$app\ogb.exe" get cable_by_us) -join '')"
# setting it up puts the user's own devices back; here is at least one more to switch to
$switch = cargo test --locked --lib windows_takes_the_default_device -- --ignored 2>&1 | Out-String
Test-That 'Windows lets the app hide its spare device and put back the default' { $switch -match '1 passed' }
if ($switch -notmatch '1 passed') { $switch }
Invoke-Quiet "$app\unins000.exe"
Test-That 'removing the app removes the driver it set up' { -not (Get-Devices) }
"        left: $((Get-Devices) + (Get-ChildItem 'C:\Program Files\VB\CABLE' -ErrorAction SilentlyContinue).Name -join ', ')"
Test-That 'and its files' { -not (Test-Path 'C:\Program Files\VB\CABLE\*') }

# someone has used the unpacked version so far
$portable = Join-Path ([IO.Path]::GetTempPath()) "ogb portable $PID"; New-Item -ItemType Directory $portable | Out-Null
'old' | Set-Content "$portable\opengamebar.exe"
'{"drunk": true}' | Set-Content "$portable\config.json"
$shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($link); $shortcut.TargetPath = "$portable\opengamebar.exe"; $shortcut.Save()
Invoke-Quiet $Setup
Test-That 'the unpacked version is taken over in its folder' { (Test-Path "$portable\ogb.exe") -and -not (Test-Path "$app\ogb.exe") }
Test-That 'with its settings' { (& "$portable\ogb.exe" get party) -match 'true' }
Invoke-Quiet "$portable\unins000.exe"
Test-That 'and can be removed' { -not (Test-Path "$portable\opengamebar.exe") }
if ($script:failed) { throw "$script:failed failed" }
'ALL OK'
