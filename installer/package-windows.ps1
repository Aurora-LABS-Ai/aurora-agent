# Puts a built program together in a folder. `scripts/build-installer.ps1` calls it.
param(
    # Where cargo built it: target/release.
    [Parameter(Mandatory)] [string] $ProfileDir,
    # A new folder.
    [Parameter(Mandatory)] [string] $Destination,
    # The `aurora` command (also what other agents talk to over MCP): aurora.exe there.
    [string] $Console,
    # x.y.z and the saved state it was built from: what Settings, About and Windows say.
    [string] $Version,
    [string] $Commit
)
$ErrorActionPreference = 'Stop'
# Where the build put Chromium: straight in the folder, or below its version's name.
$cef = Get-ChildItem -LiteralPath (Join-Path $PSScriptRoot '../third-party/cef') -Recurse -Depth 3 -Filter 'bootstrap.exe' |
    Select-Object -First 1 | ForEach-Object DirectoryName
if (-not $cef) { throw 'Chromium is not in third-party/cef: build the window first' }
$icon = Join-Path $PSScriptRoot 'AuroraAgent.ico'
$dest = New-Item -ItemType Directory -Path $Destination
$exe = Join-Path $dest.FullName 'AuroraAgent.exe'

# CEF's sandbox requires its own bootstrap. Brand the packaged copy only;
# GPUI looks up group 1 in the main executable, not in the app DLL.
Copy-Item -LiteralPath (Join-Path $cef 'bootstrap.exe') -Destination $exe
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;

public static class AuroraLauncher {
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern IntPtr BeginUpdateResourceW(string path, bool deleteExisting);
    [DllImport("kernel32.dll", SetLastError=true)]
    static extern bool UpdateResourceW(IntPtr handle, IntPtr type, IntPtr id, ushort language, byte[] bytes, int size);
    [DllImport("kernel32.dll", SetLastError=true)]
    static extern bool EndUpdateResourceW(IntPtr handle, bool discard);

    static void Put(IntPtr handle, int type, int id, byte[] bytes) {
        if (!UpdateResourceW(handle, (IntPtr)type, (IntPtr)id, 1033, bytes, bytes.Length))
            throw new Win32Exception();
    }

    public static void SetIcon(string exe, string icon) {
        byte[] ico = File.ReadAllBytes(icon);
        int count = BitConverter.ToUInt16(ico, 4);
        if (BitConverter.ToUInt32(ico, 0) != 0x10000 || count == 0 || ico.Length < 6 + 16 * count)
            throw new InvalidDataException(icon);
        var group = new byte[6 + 14 * count];
        Array.Copy(ico, group, 6);
        var handle = BeginUpdateResourceW(exe, false);
        if (handle == IntPtr.Zero) throw new Win32Exception();
        bool discard = true;
        try {
            for (int i = 0; i < count; i++) {
                int src = 6 + 16 * i, dst = 6 + 14 * i;
                int size = BitConverter.ToInt32(ico, src + 8);
                int offset = BitConverter.ToInt32(ico, src + 12);
                if (offset < 0 || size <= 0 || offset > ico.Length - size)
                    throw new InvalidDataException(icon);
                byte[] image = new byte[size];
                Array.Copy(ico, offset, image, 0, size);
                Put(handle, 3, i + 1, image);
                // RT_GROUP_ICON stores a 16-bit resource ID instead of the ICO file offset.
                Array.Copy(ico, src, group, dst, 12);
                BitConverter.GetBytes((ushort)(i + 1)).CopyTo(group, dst + 12);
            }
            Put(handle, 14, 1, group);
            Put(handle, 14, 32512, group); // CEF's original group
            discard = false;
        } finally {
            if (!EndUpdateResourceW(handle, discard)) throw new Win32Exception();
        }
    }

    // One block of a version resource: its lengths, its name, its value and what is
    // in it, each part starting on a multiple of four bytes.
    static byte[] Block(string key, bool text, byte[] value, params byte[][] inside) {
        var all = new MemoryStream();
        var write = new BinaryWriter(all, Encoding.Unicode);
        write.Write((ushort)0);
        write.Write((ushort)(text ? value.Length / 2 : value.Length));
        write.Write((ushort)(text ? 1 : 0));
        write.Write(Encoding.Unicode.GetBytes(key + "\0"));
        Pad(write);
        write.Write(value);
        foreach (byte[] part in inside) { Pad(write); write.Write(part); }
        write.Flush();
        byte[] bytes = all.ToArray();
        BitConverter.GetBytes((ushort)bytes.Length).CopyTo(bytes, 0);
        return bytes;
    }

    static void Pad(BinaryWriter write) {
        write.Flush();
        while (write.BaseStream.Position % 4 != 0) write.Write((byte)0);
        write.Flush();
    }

    static byte[] Text(string key, string value) {
        return Block(key, true, Encoding.Unicode.GetBytes(value + "\0"));
    }

    // What Task Manager and the file's properties say. CEF's own words stood there:
    // "CEF Bootstrap Application".
    public static void SetVersion(string exe, string version, string year) {
        Version v = new Version(version);
        uint high = ((uint)v.Major << 16) | (uint)v.Minor, low = (uint)Math.Max(v.Build, 0) << 16;
        var numbers = new MemoryStream();
        var write = new BinaryWriter(numbers);
        foreach (uint part in new uint[] { 0xFEEF04BD, 0x10000, high, low, high, low, 0x3F, 0, 0x40004, 1, 0, 0, 0 })
            write.Write(part);
        write.Flush();
        byte[] none = new byte[0];
        byte[] info = Block("VS_VERSION_INFO", false, numbers.ToArray(),
            Block("StringFileInfo", true, none,
                Block("040904b0", true, none,
                    Text("CompanyName", "Aurora Labs"), Text("FileDescription", "Aurora Agent"),
                    Text("FileVersion", version), Text("InternalName", "AuroraAgent"),
                    Text("LegalCopyright", "\u00a9 " + year + " Aurora Labs"),
                    Text("OriginalFilename", "AuroraAgent.exe"),
                    Text("ProductName", "Aurora Agent"), Text("ProductVersion", version))),
            Block("VarFileInfo", true, none,
                Block("Translation", false, new byte[] { 0x09, 0x04, 0xb0, 0x04 })));
        var handle = BeginUpdateResourceW(exe, false);
        if (handle == IntPtr.Zero) throw new Win32Exception();
        bool discard = true;
        try { Put(handle, 16, 1, info); discard = false; }
        finally { if (!EndUpdateResourceW(handle, discard)) throw new Win32Exception(); }
    }
}
'@
[AuroraLauncher]::SetIcon($exe, $icon)
if ($Version) {
    $today = [DateTime]::UtcNow
    [AuroraLauncher]::SetVersion($exe, $Version, $today.Year)
    $said = (Get-Item -LiteralPath $exe).VersionInfo
    if ($said.FileDescription -ne 'Aurora Agent' -or $said.ProductVersion -ne $Version) {
        throw "the program says '$($said.FileDescription)' $($said.ProductVersion), not Aurora Agent $Version"
    }
    # Read by the About page (settings/src/pages/about.rs).
    @{ version = $Version; built = $today.ToString('yyyy-MM-dd'); commit = $Commit } | ConvertTo-Json -Compress |
        Set-Content -LiteralPath (Join-Path $dest.FullName 'release.json') -Encoding UTF8
} else {
    Write-Warning 'No -Version given: About says "Development build", and Windows shows the browser''s own name.'
}
Copy-Item -LiteralPath (Join-Path $ProfileDir 'aurora_app.dll') -Destination (Join-Path $dest.FullName 'AuroraAgent.dll')
foreach ($name in 'rg.exe', 'quantum-speech.exe') {
    Copy-Item -LiteralPath (Join-Path $ProfileDir $name) -Destination $dest.FullName
}
foreach ($pattern in '*.dll', '*.pak', '*.dat', '*.bin', 'vk_swiftshader_icd.json', 'CREDITS.html', 'locales') {
    Copy-Item -Path (Join-Path $cef $pattern) -Destination $dest.FullName -Recurse
}
# Chromium that the build downloaded by itself comes without its license.
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'CHROMIUM-LICENSE.txt') -Destination (Join-Path $dest.FullName 'LICENSE.txt')
if ($Console) {
    Copy-Item -LiteralPath $Console -Destination (Join-Path $dest.FullName 'aurora.exe')
} else {
    Write-Warning 'No -Console given: this package has no aurora command and no MCP program.'
}
# Our own license; `LICENSE.txt` beside it is Chromium's.
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../LICENSE') -Destination (Join-Path $dest.FullName 'LICENSE-Aurora-Agent.txt')
# Pictures read beside the program: device frames, and the two packs of file icons.
foreach ($name in 'devices', 'material-icons', 'vscode-icons', 'aurora.png', 'aurora-rules.svg') {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot "../assets/$name") -Destination $dest.FullName -Recurse
}
# Typing help's word lists, read beside the program.
$words = New-Item -ItemType Directory -Path (Join-Path $dest.FullName 'typing-assist')
Copy-Item -Path (Join-Path $PSScriptRoot '../engine/resources/typing-assist/*.txt') -Destination $words.FullName
Write-Output $exe
