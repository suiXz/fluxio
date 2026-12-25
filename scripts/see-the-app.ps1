# Opens Fluxio on a demo repository and writes what the screen shows in windows.html.
param([string]$Repository)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;

public static class Desktop {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct Mode {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Device;
        public ushort SpecVersion, DriverVersion, Size, DriverExtra;
        public uint Fields;
        public int X, Y;
        public uint Orientation, FixedOutput;
        public short Color, Duplex, YResolution, TTOption, Collate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Form;
        public ushort LogPixels;
        public uint BitsPerPel, Width, Height, Flags, Frequency;
        public uint A, B, C, D, E, F, G, H;
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern bool EnumDisplaySettingsW(string device, int index, ref Mode mode);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern int ChangeDisplaySettingsW(ref Mode mode, uint flags);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct Spot { public int X, Y; }
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr window, ref Spot spot);

    // Left, top, width and height of the inside of a window, on the screen.
    public static int[] Inside(IntPtr window) {
        Rect rect;
        GetClientRect(window, out rect);
        var spot = new Spot();
        ClientToScreen(window, ref spot);
        return new[] { spot.X, spot.Y, rect.Right, rect.Bottom };
    }

    public static string Widest(uint most) {
        var best = new Mode();
        var mode = new Mode();
        mode.Size = (ushort)Marshal.SizeOf(typeof(Mode));
        for (int i = 0; EnumDisplaySettingsW(null, i, ref mode); i++)
            if (mode.Width <= most && mode.Width * mode.Height > best.Width * best.Height) best = mode;
        return best.Width + "x" + best.Height + " -> " + ChangeDisplaySettingsW(ref best, 0);
    }

    public static void Click(int x, int y, bool right) {
        SetCursorPos(x, y);
        System.Threading.Thread.Sleep(200);
        mouse_event(right ? 8u : 2u, 0, 0, 0, UIntPtr.Zero);
        mouse_event(right ? 16u : 4u, 0, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(1200);
    }
}
'@

[Desktop]::SetProcessDPIAware() | Out-Null
"Screen: $([Desktop]::Widest(1600))"
Start-Sleep 2

$page = [System.Text.StringBuilder]::new()
$page.Append('<!doctype html><meta charset="utf-8"><title>Fluxio on Windows</title><style>body{font:14px sans-serif;margin:16px}img{max-width:100%;border:1px solid #888;display:block;margin:4px 0 24px}</style>') | Out-Null

function Picture([string]$Name) {
    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = [System.Drawing.Bitmap]::new($screen.Width, $screen.Height)
    $graphics = [System.Drawing.Graphics]::FromImage($image)
    $graphics.CopyFromScreen(0, 0, 0, 0, $image.Size)
    $stream = [System.IO.MemoryStream]::new()
    $image.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
    $data = [Convert]::ToBase64String($stream.ToArray())
    $page.Append("<h3>$Name</h3><img src=""data:image/png;base64,$data"">") | Out-Null
    "$Name`: $($screen.Width)x$($screen.Height), $([int]($stream.Length / 1KB)) KB"
}

function Press([string]$Keys) {
    [System.Windows.Forms.SendKeys]::SendWait($Keys)
    Start-Sleep -Milliseconds 1500
}

$settings = "$env:APPDATA\Fluxio"
New-Item -ItemType Directory -Force $settings | Out-Null
$log = "$env:RUNNER_TEMP\fluxio.log"

function Launch([string]$Language, [string]$Theme, [string]$Appearance) {
    @{ welcomed = $true; language = $Language; theme = $Theme; appearance = $Appearance } | ConvertTo-Json |
        Set-Content "$settings\settings.json" -Encoding utf8NoBOM
    $script:app = Start-Process target\debug\fluxio.exe -ArgumentList "`"$Repository`"" -PassThru -RedirectStandardError $log
    Start-Sleep 12
    $script:app.Refresh()
    [Desktop]::SetForegroundWindow($script:app.MainWindowHandle) | Out-Null
    Start-Sleep 1
}

# Clicks inside the window; from its right edge when $X is negative.
function Click-Inside([int]$X, [int]$Y) {
    $inside = [Desktop]::Inside($script:app.MainWindowHandle)
    if ($X -lt 0) { $X += $inside[2] }
    [Desktop]::Click($inside[0] + $X, $inside[1] + $Y, $false)
}

try {
    Launch 'en' 'lagon' 'light'
    Picture 'Start'
    "Running: $(-not $app.HasExited), window: $($app.MainWindowTitle), inside: $([Desktop]::Inside($app.MainWindowHandle))"
    Press '{F10}'
    Picture 'The menus, with F10'
    Press '{ESC}'
    Click-Inside 25 23
    $inside = [Desktop]::Inside($app.MainWindowHandle)
    [Desktop]::SetCursorPos($inside[0] + 60, $inside[1] + 58) | Out-Null
    Start-Sleep 1
    Picture 'The menus, with their button, on File'
    Click-Inside 25 23
    Picture 'Closed by the same button'
    Click-Inside -51 23
    Picture 'Maximized by its button'
    "Inside: $([Desktop]::Inside($app.MainWindowHandle))"
    Press '^,'
    Start-Sleep 2
    Picture 'Settings'
    Press '^w'
    Click-Inside -51 23
    Picture 'Restored by the same button'
    Click-Inside -17 23
    Start-Sleep 2
    "Closed by its button: $($app.HasExited)"
    if (-not $app.HasExited) { $app.Kill() }
    Launch 'fr' 'recif' 'dark'
    Press '{F10}'
    Picture 'Recif, dark, in French'
}
finally {
    Set-Content windows.html $page.ToString() -Encoding utf8NoBOM
    if (Test-Path $log) { Get-Content $log | Select-Object -Last 30 }
    if ($app -and -not $app.HasExited) { $app.Kill() }
}
