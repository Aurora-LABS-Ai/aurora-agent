# Builds Aurora Agent on this PC and makes its installer.
#
#   .\build-installer                      from the repository's folder
#   .\build-installer -Version 0.3.0       another version than app/Cargo.toml says
#   .\build-installer -BuildFolder D:\out  build output somewhere else (a fast disk)
#   .\build-installer -Stay                wait for Enter at the end (in a window of its own)
#
# Or double-click build-installer.cmd: its window then waits for Enter by itself.
#
# The first time compiles everything and takes long; after that only what changed.
# The installer is written to dist\. The build folder can also be named once for good,
# in a file `.build-folder` beside this repository's README. When the build fails, all
# its errors are in dist\build-errors.txt.
#
# Needs: Rust (the right version comes by itself), Visual Studio's C++ tools, CMake,
# Ninja and Inno Setup 6.
param([string]$Version, [string]$BuildFolder, [switch]$Stay)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$clock = [Diagnostics.Stopwatch]::StartNew()

function Show-Step([string]$Text) {
    Write-Host ''
    Write-Host ('{0:mm\:ss}  {1}' -f $clock.Elapsed, $Text) -ForegroundColor Cyan
}

function Find-Tool([string]$Name, [string[]]$Places, [string]$Where) {
    $found = Get-Command $Name -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($found) { return $found.Source }
    foreach ($place in $Places) { if (Test-Path -LiteralPath $place) { return $place } }
    throw "$Name was not found. Install it from $Where and run this again."
}

# Whether build-installer.cmd was double-clicked. Its window would close with the
# last line unread.
function Test-DoubleClicked {
    try {
        $me = Get-CimInstance Win32_Process -Filter "ProcessId = $PID" -ErrorAction Stop
        $shell = Get-CimInstance Win32_Process -Filter "ProcessId = $($me.ParentProcessId)" -ErrorAction Stop
        $above = Get-CimInstance Win32_Process -Filter "ProcessId = $($shell.ParentProcessId)" -ErrorAction Stop
        return $shell.Name -eq 'cmd.exe' -and $above.Name -eq 'explorer.exe'
    }
    catch {
        Write-Host "What started this build could not be read ($($_.Exception.Message)): the window will not wait at the end." -ForegroundColor Yellow
        return $false
    }
}

function Build-Installer {
    Show-Step 'Step 1 of 4: looking for the tools'
    $null = Find-Tool 'cargo.exe' @("$HOME\.cargo\bin\cargo.exe") 'https://rustup.rs'
    $null = Find-Tool 'cmake.exe' @() 'https://cmake.org/download'
    $null = Find-Tool 'ninja.exe' @() 'https://ninja-build.org'
    $inno = Find-Tool 'ISCC.exe' @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") 'https://jrsoftware.org/isdl.php'

    if (-not $Version) {
        $line = Select-String -LiteralPath "$root\app\Cargo.toml" -Pattern '^version\s*=\s*"(\d+\.\d+\.\d+)"' | Select-Object -First 1
        if (-not $line) { throw 'app\Cargo.toml has no version' }
        $Version = $line.Matches[0].Groups[1].Value
    }
    if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "a version is three numbers, such as 0.3.0, not '$Version'" }

    if (-not $BuildFolder -and (Test-Path -LiteralPath "$root\.build-folder")) {
        $BuildFolder = (Get-Content -LiteralPath "$root\.build-folder" -TotalCount 1).Trim()
    }
    if (-not $BuildFolder) { $BuildFolder = "$root\target" }
    $null = New-Item -ItemType Directory -Force $BuildFolder
    $BuildFolder = (Resolve-Path -LiteralPath $BuildFolder).ProviderPath
    # Out of space in the middle ends in errors that name anything but the disk.
    $free = (Get-Item -LiteralPath $BuildFolder).PSDrive.Free / 1GB
    $need = if (Test-Path "$BuildFolder\release\aurora_app.dll") { 4 } else { 12 }
    if ($free -lt $need) { throw ('{0} has {1:N0} GB free; the build needs about {2} GB' -f $BuildFolder, $free, $need) }

    $dist = New-Item -ItemType Directory -Force "$root\dist"
    $errors = "$dist\build-errors.txt"
    if (Test-Path -LiteralPath $errors) { Remove-Item -LiteralPath $errors }
    $commit = $null
    try { $commit = git -C $root rev-parse --short=10 HEAD 2>$null } catch { }
    if ($LASTEXITCODE -or -not $commit) { $commit = 'not saved' }
    Write-Host "Aurora Agent $Version, built in $BuildFolder"

    Show-Step 'Step 2 of 4: compiling (the bar counts the parts; the last few take longest)'
    # The window and the `aurora` command in one go: what they share is compiled once.
    $what = 'build', '--release', '--locked', '--target-dir', $BuildFolder, '-p', 'aurora-window', '-p', 'aurora', '--lib', '--bin', 'aurora'
    Push-Location $root
    try {
        cargo @what
        if ($LASTEXITCODE) {
            # Again, only what failed, for a file with every error in it.
            Show-Step 'It did not compile. Writing all errors to a file'
            $ErrorActionPreference = 'Continue'
            cmd /c "cargo $($what -join ' ') --keep-going --color never > `"$errors`" 2>&1"
            throw "the build failed; every error is in $errors"
        }
    }
    finally { Pop-Location }

    Show-Step 'Step 3 of 4: putting the program together'
    $packed = Join-Path $BuildFolder 'packed'
    if (Test-Path -LiteralPath $packed) { Remove-Item -LiteralPath $packed -Recurse -Force }
    $null = & "$root\installer\package-windows.ps1" -ProfileDir "$BuildFolder\release" -Destination $packed `
        -Console "$BuildFolder\release\aurora.exe" -Version $Version -Commit $commit

    Show-Step 'Step 4 of 4: making the installer'
    & $inno /Q "/DSource=$packed" "/DVersion=$Version" "/DOut=$dist" "/DIcon=$root\installer\AuroraAgent.ico" "$root\installer\AuroraAgent.iss"
    if ($LASTEXITCODE) { throw 'the installer could not be made' }
    Remove-Item -LiteralPath $packed -Recurse -Force

    $setup = Get-Item "$dist\Aurora-Agent-Setup-$Version.exe"
    Write-Host ''
    Write-Host ('{0:mm\:ss}  Done: {1} ({2:N0} MB)' -f $clock.Elapsed, $setup.FullName, ($setup.Length / 1MB)) -ForegroundColor Green
}

$ended = 0
$waits = $Stay -or (Test-DoubleClicked)
$null = New-Item -ItemType Directory -Force "$root\dist"
Remove-Item -LiteralPath "$root\dist\last-build.txt" -ErrorAction SilentlyContinue
try { Build-Installer }
catch {
    Write-Host ''
    Write-Host ('{0:mm\:ss}  Stopped: {1}' -f $clock.Elapsed, $_.Exception.Message) -ForegroundColor Red
    $ended = 1
}
# For whoever waits for this build without seeing it.
Set-Content -LiteralPath "$root\dist\last-build.txt" -Value ('{0} after {1:mm\:ss}' -f $(if ($ended) { 'failed' } else { 'done' }), $clock.Elapsed)
if ($waits) { Write-Host ''; $null = Read-Host 'Press Enter to close this window' }
exit $ended
