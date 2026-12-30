# Capture the settings example's own window to a picture. The window opens off
# screen without taking the keyboard, one at a time, and is closed afterwards.
#
#   capture.ps1 -Exe <settings.exe> -Out <folder> -Shots "name=--page agent", ...
param([string]$Exe, [string]$Out, [string[]]$Shots, [int]$Wait = 2)
Add-Type -AssemblyName System.Drawing
if (-not ("Shot.Win" -as [type])) {
  Add-Type -Namespace Shot -Name Win -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool PrintWindow(System.IntPtr h, System.IntPtr dc, uint flags);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool GetClientRect(System.IntPtr h, out RECT r);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern System.IntPtr SetThreadDpiAwarenessContext(System.IntPtr c);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern uint GetDpiForWindow(System.IntPtr h);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool SetWindowPos(System.IntPtr h, System.IntPtr after, int x, int y, int cx, int cy, uint flags);
public struct RECT { public int Left, Top, Right, Bottom; }
'@
}
[void][Shot.Win]::SetThreadDpiAwarenessContext([IntPtr](-4))
$env:GPUI_DISABLE_DIRECT_COMPOSITION = "true"
$env:AURORA_SHOT = "1"
New-Item -ItemType Directory -Force $Out | Out-Null
foreach ($shot in $Shots) {
  $name, $args_ = $shot -split "=", 2
  $p = Start-Process -FilePath $Exe -ArgumentList "--away $args_" -PassThru -RedirectStandardError "$Out\$name.log"
  try {
    $deadline = (Get-Date).AddSeconds(20)
    do { Start-Sleep -Milliseconds 200; $p.Refresh() } while ($p.MainWindowHandle -eq 0 -and (Get-Date) -lt $deadline -and -not $p.HasExited)
    if ($p.HasExited) { "$name EXITED $($p.ExitCode)"; continue }
    # A window opened off screen gets the display's size, so set the size
    # asked for here: 1080 x 900, or `--width N` (in the app's own units).
    Start-Sleep -Milliseconds 500
    $p.Refresh()
    $width = if ($args_ -match "--width (\d+)") { [int]$Matches[1] } else { 1080 }
    $scale = [Shot.Win]::GetDpiForWindow($p.MainWindowHandle) / 96.0
    # No move, no reorder, no focus.
    [void][Shot.Win]::SetWindowPos($p.MainWindowHandle, [IntPtr]::Zero, 0, 0, [int]($width * $scale), [int](900 * $scale), 0x16)
    Start-Sleep -Seconds $Wait
    $p.Refresh()
    $r = New-Object Shot.Win+RECT
    [void][Shot.Win]::GetClientRect($p.MainWindowHandle, [ref]$r)
    $bmp = New-Object System.Drawing.Bitmap $r.Right, $r.Bottom
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $dc = $g.GetHdc()
    $ok = [Shot.Win]::PrintWindow($p.MainWindowHandle, $dc, 3)
    $g.ReleaseHdc($dc); $g.Dispose()
    $bmp.Save("$Out\$name.png"); $bmp.Dispose()
    "$name $($r.Right)x$($r.Bottom) ok=$ok"
  } finally {
    if (-not $p.HasExited) { $p.Kill(); $p.WaitForExit(5000) | Out-Null }
  }
  if ((Get-Item "$Out\$name.log").Length -eq 0) { Remove-Item "$Out\$name.log" }
}
