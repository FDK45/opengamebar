# Window, tray and overlay on a real Windows desktop. Made for the runner: it opens windows,
# so do not start it on a computer someone is using.
param([string]$Programs, [string]$Pictures)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'Only for the runner; it would open windows on your screen.' }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class Win {
  public struct Rect { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect r);
  public struct Limits { public int A, B, C, D, E, F, MinWidth, MinHeight, MaxWidth, MaxHeight; }
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, ref Limits l);
  [DllImport("user32.dll", EntryPoint="SendMessageW")] public static extern IntPtr Ask(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int s);
  [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
  public struct Spot { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref Spot p);
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, IntPtr e);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, IntPtr e);
}
'@
New-Item -ItemType Directory -Force $Pictures | Out-Null
$app = Resolve-Path "$Programs/opengamebar.exe"; $ogb = Resolve-Path "$Programs/ogb.exe"
$env:OPENGAMEBAR_DIR = Join-Path ([IO.Path]::GetTempPath()) "ogb-$PID"; New-Item -ItemType Directory $env:OPENGAMEBAR_DIR | Out-Null
$env:GALLIUM_DRIVER = 'llvmpipe' # Mesa on the processor
$script:failed = 0
function Test-That($name, [scriptblock]$ok) {
  foreach ($i in 1..100) { if (& $ok) { "ok      $name"; return }; Start-Sleep -Milliseconds 100 }
  "FAILED  $name"; $script:failed++
}
function Get-Main { [Win]::FindWindow([NullString]::Value, 'OpenGameBar') }
function Get-Tray { [Win]::FindWindow('OpenGameBarTray', [NullString]::Value) }
function Get-Overlay { [Win]::FindWindow([NullString]::Value, 'OpenGameBar Overlay') }
function Test-Shown($window) {
  $cloaked = 0; [void][Win]::DwmGetWindowAttribute($window, 14, [ref]$cloaked, 4)
  $window -ne [IntPtr]::Zero -and $cloaked -eq 0 -and [Win]::IsWindowVisible($window)
}
# Ctrl and a key, held as long as a finger does; SendKeys lets go at once and the app may miss it
function Send-Shortcut($key) {
  [Win]::keybd_event(0x11, 0, 0, 0); [Win]::keybd_event($key, 0, 0, 0); Start-Sleep -Milliseconds 120
  [Win]::keybd_event($key, 0, 2, 0); [Win]::keybd_event(0x11, 0, 2, 0)
}
function Get-Picture($name) {
  $area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $picture = [Drawing.Bitmap]::new($area.Width, $area.Height)
  [Drawing.Graphics]::FromImage($picture).CopyFromScreen($area.Location, [Drawing.Point]::Empty, $area.Size)
  $picture.Save((Join-Path (Resolve-Path $Pictures) "$name.png")); $picture
}
& $ogb set language en theme dark overlay_only_in_game off | Out-Null

$log = Join-Path (Resolve-Path $Pictures) 'app.log'
$process = Start-Process $app -PassThru -RedirectStandardError $log
$null = $process.Handle # otherwise the exit code is lost
Test-That 'the window opens' { Test-Shown (Get-Main) }
Test-That 'the tray icon is there' { (Get-Tray) -ne [IntPtr]::Zero }
Start-Sleep 2; Get-Picture 'window' | Out-Null
if ($process.HasExited) { Get-Content $log; throw "the app ended by itself with $($process.ExitCode)" }
# what Windows asks for when someone drags the border
$limits = [Win+Limits]::new(); [void][Win]::SendMessage((Get-Main), 0x24, 0, [ref]$limits)
"        widest window $($limits.MaxWidth)"
Test-That 'the window does not get wider than its content' { $limits.MaxWidth -gt 900 -and $limits.MaxWidth -lt 1060 }
[void][Win]::PostMessage((Get-Main), 0x10, 0, 0)
Test-That 'closing hides the window' { -not (Test-Shown (Get-Main)) }
Test-That 'and the app keeps running' { -not $process.HasExited }
Start-Sleep 1; Get-Picture 'closed' | Out-Null
[void][Win]::PostMessage((Get-Tray), 0x8001, 0, 0x202)
Test-That 'a click on the tray icon opens it again' { Test-Shown (Get-Main) }
[void][Win]::PostMessage((Get-Main), 0x10, 0, 0)
Test-That 'closes again' { -not (Test-Shown (Get-Main)) }
$second = Start-Process $app -PassThru
Test-That 'a second start ends by itself' { $second.HasExited }
Test-That 'and brings back the first window' { Test-Shown (Get-Main) }
[void][Win]::PostMessage((Get-Main), 0x10, 0, 0)
Test-That 'closes a third time' { -not (Test-Shown (Get-Main)) }

# a plain white window takes the place of the game
$game = [Windows.Forms.Form]@{ FormBorderStyle = 'None'; WindowState = 'Maximized'; BackColor = 'White'; Text = 'Game' }
$game.Show(); $game.Activate(); [Windows.Forms.Application]::DoEvents(); Start-Sleep 1
$before = [Win]::GetForegroundWindow()
& $ogb overlay set Performance always | Out-Null
Test-That 'the overlay appears while the window is closed' { [Windows.Forms.Application]::DoEvents(); Test-Shown (Get-Overlay) }
Start-Sleep 3; [Windows.Forms.Application]::DoEvents()
$picture = Get-Picture 'overlay'
Test-That 'the overlay does not take the focus' { [Win]::GetForegroundWindow() -eq $before }
Test-That 'clicks go through the overlay' { ([Win]::GetWindowLong((Get-Overlay), -20) -band 0x20) -ne 0 }
$r = [Win+Rect]::new(); [void][Win]::GetWindowRect((Get-Overlay), [ref]$r)
# only the content may be visible, no frame around the empty rest of the window
$rows = 0; $blocks = 0; $inside = $false
foreach ($y in ([Math]::Max(0, $r.Top - 4))..([Math]::Min($picture.Height, $r.Bottom + 4) - 1)) {
  $dark = 0
  foreach ($x in $r.Left..($r.Right - 1)) { if ($x -ge 0 -and $x -lt $picture.Width -and $picture.GetPixel($x, $y).GetBrightness() -lt 0.97) { $dark++ } }
  if ($dark -gt 0) { $rows++; if (-not $inside) { $blocks++ } }
  $inside = $dark -gt 0
}
"        overlay window $($r.Right - $r.Left) x $($r.Bottom - $r.Top), $rows rows painted in $blocks block(s)"
Test-That 'the overlay shows its content' { $rows -gt 15 }
Test-That 'and no frame around the empty rest' { $rows -lt ($r.Bottom - $r.Top) / 2 }
Test-That 'not even a line' { $blocks -eq 1 }
# Windows animates every new window, so messages must not open one each time
$window = Get-Overlay
foreach ($round in 1..3) {
  & $ogb overlay set Performance off | Out-Null
  Test-That 'the overlay goes away' { [Windows.Forms.Application]::DoEvents(); -not (Test-Shown (Get-Overlay)) }
  & $ogb overlay set Performance always | Out-Null
  Test-That 'and comes back' { [Windows.Forms.Application]::DoEvents(); Test-Shown (Get-Overlay) }
  Test-That 'in the same window' { (Get-Overlay) -eq $window }
}
Test-That 'without taking the focus' { [Win]::GetForegroundWindow() -eq $before }
Start-Sleep 1; Get-Picture 'overlay-again' | Out-Null
& $ogb overlay set Performance off | Out-Null
Test-That 'the overlay goes away' { [Windows.Forms.Application]::DoEvents(); -not (Test-Shown (Get-Overlay)) }

# a message of another program, through the real notifications of Windows
$send = {
  param($title, $text)
  $null = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]
  $null = [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom, ContentType = WindowsRuntime]
  $xml = [Windows.Data.Xml.Dom.XmlDocument]::new()
  $xml.LoadXml("<toast><visual><binding template='ToastGeneric'><text>$title</text><text>$text</text></binding></visual></toast>")
  $id = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe'
  [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($id).Show([Windows.UI.Notifications.ToastNotification]::new($xml))
}
function Send-Message($title, $text) { powershell.exe -NoProfile -Command $send -args $title, $text | Out-Host }
foreach ($part in 'Loud', 'MicMuted', 'Volume', 'Status', 'Music', 'VoiceChat', 'Recording', 'Notices') { & $ogb overlay set $part off | Out-Null }
Send-Message 'Old' 'Sent before it was switched on'
& $ogb messages add 'Windows PowerShell' | Out-Null
$old = $false
foreach ($i in 1..40) { [Windows.Forms.Application]::DoEvents(); if (Test-Shown (Get-Overlay)) { $old = $true }; Start-Sleep -Milliseconds 100 }
Test-That 'older messages stay away' { -not $old }
# administrators may not read them, and on GitHub everything runs as administrator
$probe = {
  Add-Type -AssemblyName System.Runtime.WindowsRuntime
  $null = [Windows.UI.Notifications.Management.UserNotificationListener, Windows.UI.Notifications.Management, ContentType = WindowsRuntime]
  $null = [Windows.UI.Notifications.UserNotification, Windows.UI.Notifications, ContentType = WindowsRuntime]
  $wait = [WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | Select-Object -First 1
  $list = [Windows.UI.Notifications.Management.UserNotificationListener]::Current.GetNotificationsAsync(1)
  try { $wait.MakeGenericMethod([Collections.Generic.IReadOnlyList[Windows.UI.Notifications.UserNotification]]).Invoke($null, @($list)).Wait(); 'readable' } catch { "refused: $($_.Exception.GetBaseException().Message)" }
}
$access = "$(powershell.exe -NoProfile -Command $probe)"
Send-Message 'Anna' 'Are you coming?'
if ($access -match '^refused') {
  "skip  messages in the overlay: Windows does not let anyone read them here ($access)"
} else {
  Test-That 'a new message shows in the overlay' { [Windows.Forms.Application]::DoEvents(); Test-Shown (Get-Overlay) }
  Start-Sleep -Milliseconds 500; Get-Picture 'message' | Out-Null
}
Test-That 'and goes by itself' { [Windows.Forms.Application]::DoEvents(); -not (Test-Shown (Get-Overlay)) }
& $ogb messages remove 'Windows PowerShell' | Out-Null
foreach ($part in 'Loud', 'MicMuted', 'Volume', 'Status', 'Music', 'VoiceChat', 'Recording', 'Notices') { & $ogb overlay set $part events | Out-Null }

# Windows must not have a row of pixels of its own at the top, it paints that white
function Test-Whole($window) {
  $r = [Win+Rect]::new(); $p = [Win+Spot]::new(); [void][Win]::GetWindowRect($window, [ref]$r); [void][Win]::ClientToScreen($window, [ref]$p)
  $p.X -eq $r.Left -and $p.Y -eq $r.Top
}
Test-That 'the overlay has no line at the top' { Test-Whole (Get-Overlay) }

# the quick menu over the window in front
function Get-Menu { [Win]::FindWindow([NullString]::Value, 'OpenGameBar quick menu') }
$game.Activate(); [Windows.Forms.Application]::DoEvents()
& $ogb bind add Ctrl+F7 Menu | Out-Null; Start-Sleep 1
Send-Shortcut 0x76
Test-That 'the shortcut opens the quick menu' { [Windows.Forms.Application]::DoEvents(); Test-Shown (Get-Menu) }
Start-Sleep 1; Get-Picture 'menu' | Out-Null
Test-That 'the quick menu has the keyboard' { [Windows.Forms.Application]::DoEvents(); [Win]::GetForegroundWindow() -eq (Get-Menu) }
Test-That 'and no line at the top' { Test-Whole (Get-Menu) }
[Windows.Forms.SendKeys]::SendWait('{ESC}')
Test-That 'Escape closes the quick menu' { [Windows.Forms.Application]::DoEvents(); -not (Test-Shown (Get-Menu)) }
Test-That 'and the game is in front again' { [Windows.Forms.Application]::DoEvents(); [Win]::GetForegroundWindow() -eq $game.Handle }

# arranging the overlay with the mouse, over the window in front
function Get-Arranging { [Win]::FindWindow([NullString]::Value, 'OpenGameBar arranging') }
function Move-Mouse($x, $y) { [void][Win]::SetCursorPos($x, $y); Start-Sleep -Milliseconds 60; [Windows.Forms.Application]::DoEvents() }
& $ogb bind add Ctrl+F6 Arrange | Out-Null; Start-Sleep 1
Send-Shortcut 0x75
Test-That 'the shortcut opens arranging' { [Windows.Forms.Application]::DoEvents(); Test-Shown (Get-Arranging) }
Start-Sleep 1; Get-Picture 'arrange' | Out-Null
$area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
Move-Mouse 100 60; [Win]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 100
foreach ($i in 1..8) { Move-Mouse (100 + ($area.Width - 200) * $i / 8) (60 + ($area.Height - 120) * $i / 8) }
[Win]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
Test-That 'the overlay stays where it is dropped' { (& $ogb get overlay_anchor) -match 'bottom-right' }
Start-Sleep 1; Get-Picture 'arranged' | Out-Null
[Windows.Forms.SendKeys]::SendWait('{ESC}')
Test-That 'Escape ends arranging' { [Windows.Forms.Application]::DoEvents(); -not (Test-Shown (Get-Arranging)) }
$game.Close()

[void][Win]::PostMessage((Get-Tray), 0x10, 0, 0)
Test-That 'quits cleanly while hidden' { $process.HasExited }
Test-That 'without an error' { $process.ExitCode -eq 0 }

# started with Windows: only the icon, no window
$game = [Windows.Forms.Form]@{ FormBorderStyle = 'None'; WindowState = 'Maximized'; BackColor = 'White'; Text = 'Game' }
$game.Show(); $game.Activate(); [Windows.Forms.Application]::DoEvents(); Start-Sleep 1
$front = [Win]::GetForegroundWindow()
if ($front -ne $game.Handle) { "        note: the game window did not get the focus" }
# without a console of its own, which would take the focus and only exists in this debug build
$quiet = Start-Process $app -ArgumentList '--tray' -PassThru -NoNewWindow; $null = $quiet.Handle
Test-That 'the tray icon is there after a quiet start' { (Get-Tray) -ne [IntPtr]::Zero }
$seen = $false; $stolen = $false
foreach ($i in 1..60) { if (Test-Shown (Get-Main)) { $seen = $true }; if ([Win]::GetForegroundWindow() -ne $front) { $stolen = $true }; [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 100 }
Test-That 'and no window appears' { -not $seen }
Test-That 'it is really hidden, not only invisible' { -not [Win]::IsWindowVisible((Get-Main)) }
Test-That 'and the game keeps the focus all the time' { -not $stolen }
$game.Close()
[void][Win]::PostMessage((Get-Tray), 0x8001, 0, 0x202)
Test-That 'a click on the icon opens it' { Test-Shown (Get-Main) }
# what Windows sends on shutdown; the process may be gone as soon as this returns
$tray = Get-Tray
Test-That 'agrees to a shutdown' { [Win]::Ask($tray, 0x11, 0, 0) -eq 1 }
$took = Measure-Command { [void][Win]::Ask($tray, 0x16, 1, 0) }
"        put everything back in $([int]$took.TotalMilliseconds) ms"
Test-That 'puts everything back before the shutdown goes on' { $took.TotalSeconds -lt 3 }
Test-That 'quits cleanly' { $quiet.HasExited -and $quiet.ExitCode -eq 0 }
if (-not $quiet.HasExited) { $quiet.Kill() }
if (-not $process.HasExited) { $process.Kill() }
Get-Content $log
Remove-Item -Recurse -Force $env:OPENGAMEBAR_DIR
if ($script:failed) { throw "$script:failed failed" }
'ALL OK'
