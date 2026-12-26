# Draws one of an app's windows into a PNG, at any size, whatever is on the screen.
#
#   powershell -ExecutionPolicy Bypass -File tools/print-window.ps1 -ProcessId 1234 -Out shot.png
#
# shoot-window.ps1 photographs the screen, so the picture can be no larger than the screen and
# carries anything that lies over the window. The Store pictures are 3200 x 1800, and the machine
# they were taken on that day had a 2560 x 1600 screen and another app's panel pinned to the top of
# it. This asks Windows to draw the window instead (PrintWindow, with the flag that includes what
# a WebView draws), which works for the parts of it that are off the screen as well.
#
# What it cannot draw is the wallpaper material beyond the screen's edge: that part comes out a
# different shade. Turn the app's translucency off for a picture larger than the screen.
#
# -Width and -Height set the client area first. -NotTitle picks the window that is not the one
# named, which is how the compose window is told from the main one. Without -ClientOnly the
# caption is included, as it should be for a window that is shown lying over another.

param(
    [Parameter(Mandatory)][int]$ProcessId,
    [string]$Out = 'window.png',
    [string]$Title = '',
    [string]$NotTitle = '',
    [int]$Width = 0,
    [int]$Height = 0,
    [switch]$ClientOnly
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public class PrintedWindow {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int size);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int t, uint flags);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  public static List<KeyValuePair<IntPtr, string>> Of(int wanted) {
    var found = new List<KeyValuePair<IntPtr, string>>();
    EnumWindows((h, l) => {
      int pid; GetWindowThreadProcessId(h, out pid);
      if (pid == wanted && IsWindowVisible(h)) {
        var text = new StringBuilder(512); GetWindowText(h, text, 512);
        if (text.Length > 0) found.Add(new KeyValuePair<IntPtr, string>(h, text.ToString()));
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
'@

[void][PrintedWindow]::SetProcessDPIAware()

$window = [PrintedWindow]::Of($ProcessId) |
    Where-Object { (-not $Title -or $_.Value -eq $Title) -and (-not $NotTitle -or $_.Value -ne $NotTitle) } |
    Select-Object -First 1
if (-not $window) { throw "process $ProcessId has no such window" }
$handle = $window.Key

$outer = New-Object PrintedWindow+RECT
$client = New-Object PrintedWindow+RECT
$frame = New-Object PrintedWindow+RECT

if ($Width -gt 0) {
    [void][PrintedWindow]::GetWindowRect($handle, [ref]$outer)
    [void][PrintedWindow]::GetClientRect($handle, [ref]$client)
    $w = $Width + ($outer.Right - $outer.Left) - $client.Right
    $t = $Height + ($outer.Bottom - $outer.Top) - $client.Bottom
    # Sized where it is: not moved, not raised, not given the focus.
    [void][PrintedWindow]::SetWindowPos($handle, [IntPtr]::Zero, 0, 0, $w, $t, 0x16)
    Start-Sleep -Milliseconds 1500
}

[void][PrintedWindow]::GetWindowRect($handle, [ref]$outer)
[void][PrintedWindow]::GetClientRect($handle, [ref]$client)
# The window's rectangle includes an invisible border it is resized by; the frame is what shows.
[void][PrintedWindow]::DwmGetWindowAttribute($handle, 9, [ref]$frame, 16)

if ($ClientOnly) { $size = @($client.Right, $client.Bottom); $flags = 3 }
else { $size = @(($outer.Right - $outer.Left), ($outer.Bottom - $outer.Top)); $flags = 2 }

$picture = New-Object System.Drawing.Bitmap $size[0], $size[1]
$graphics = [System.Drawing.Graphics]::FromImage($picture)
$dc = $graphics.GetHdc()
$drawn = [PrintedWindow]::PrintWindow($handle, $dc, $flags)
$graphics.ReleaseHdc($dc)
$graphics.Dispose()
if (-not $drawn) { throw 'Windows would not draw that window' }

if (-not $ClientOnly) {
    $cut = New-Object System.Drawing.Rectangle ($frame.Left - $outer.Left), ($frame.Top - $outer.Top), ($frame.Right - $frame.Left), ($frame.Bottom - $frame.Top)
    $whole = $picture
    $picture = $whole.Clone($cut, $whole.PixelFormat)
    $whole.Dispose()
}

$picture.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
"$($window.Value): $($picture.Width) x $($picture.Height) -> $Out"
$picture.Dispose()
