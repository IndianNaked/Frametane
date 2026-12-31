# Builds the Windows release: target\windows\Frametane-<version>-windows-x64,
# a folder that runs from anywhere, and the same as a .zip.
# Rust, the crates (Cargo.lock) and FFmpeg (setup-windows.ps1) are pinned.
#
# Usage: powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1
#        [-Profile fast-release]   quicker build without LTO, for local tests
#        [-Out <folder>]           instead of target\windows, e.g. while a build runs there
param([string]$Profile = 'release', [string]$Out)
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot

& (Join-Path $PSScriptRoot 'setup-windows.ps1')
. (Join-Path $PSScriptRoot 'windows-env.ps1')
. (Join-Path $PSScriptRoot 'windows-paths.ps1')

function Invoke-Checked([string]$Exe, [string[]]$Arguments) {
    # cargo reports progress on stderr, which is not an error.
    $ErrorActionPreference = 'Continue'
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Exe failed with exit code $LASTEXITCODE" }
}

# It would replace the flags of .cargo\config.toml.
Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
Push-Location $Root
try {
    Invoke-Checked 'cargo' (@('build') + $CargoPathArguments + @('--locked', '-p', 'vv-app', '-p', 'vv-streamdeck', '--profile', $Profile))
} finally {
    Pop-Location
}

$Version = [regex]::Match((Get-Content (Join-Path $Root 'Cargo.toml') -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
$Name = "Frametane-$Version-windows-x64"
if (-not $Out) { $Out = Join-Path $Root 'target\windows' }
$Dist = Join-Path $Out $Name
if (Test-Path $Dist) { Remove-Item -Recurse -Force $Dist }
New-Item -ItemType Directory -Force $Dist | Out-Null

$Exe = Join-Path $Dist 'frametane.exe'
Copy-Item (Join-Path $Root "target\$Profile\vv-app.exe") $Exe
$DeckExe = Join-Path $Dist 'frametane-streamdeck.exe'
Copy-Item (Join-Path $Root "target\$Profile\frametane-streamdeck.exe") $DeckExe
Assert-NoLocalPaths $Exe, $DeckExe
# To read the crash reports of this build with; not part of the package.
Copy-Item (Join-Path $Root "target\$Profile\vv_app.pdb") (Join-Path $Out "$Name-$((Get-FileHash $Exe).Hash.Substring(0, 12).ToLower()).pdb")
Copy-Item (Join-Path $env:FFMPEG_DIR 'bin\*.dll') $Dist
Copy-Item (Join-Path $Root 'LICENSE') (Join-Path $Dist 'LICENSE.txt')
Copy-Item (Join-Path $env:FFMPEG_DIR 'LICENSE') (Join-Path $Dist 'LICENSE-FFmpeg.txt')
Copy-Item (Join-Path $env:FRAMETANE_SVPFLOW_DIR '*.dll') $Dist
Copy-Item (Join-Path $env:FRAMETANE_SVPFLOW_DIR 'LICENSE') (Join-Path $Dist 'LICENSE-Open-SVPFlow.txt')

# The C++ runtime beside the executable: a clean Windows does not have it.
$VsWhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$Vs = & $VsWhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$Crt = Get-ChildItem (Join-Path $Vs 'VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT') -Directory |
    Sort-Object FullName | Select-Object -Last 1
if (-not $Crt) { throw 'The Visual C++ redistributable files were not found' }
$DumpBin = Get-ChildItem (Join-Path $Vs 'VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe') |
    Sort-Object FullName | Select-Object -Last 1

# Every DLL imported must be in the folder or part of Windows.
$Pending = New-Object System.Collections.Queue
Get-ChildItem $Dist -Include *.exe, *.dll -Recurse | ForEach-Object { $Pending.Enqueue($_.FullName) }
while ($Pending.Count) {
    $File = $Pending.Dequeue()
    $Imports = & $DumpBin.FullName /nologo /dependents $File |
        ForEach-Object { if ($_ -match '^\s+(\S+\.dll)\s*$') { $Matches[1] } }
    foreach ($Dll in $Imports) {
        if (Test-Path (Join-Path $Dist $Dll)) { continue }
        $FromCrt = Join-Path $Crt.FullName $Dll
        if (Test-Path $FromCrt) {
            Copy-Item $FromCrt $Dist
            $Pending.Enqueue((Join-Path $Dist $Dll))
        } elseif ($Dll -notmatch '^(api|ext)-ms-' -and
            -not (Test-Path (Join-Path $env:SystemRoot "System32\$Dll"))) {
            throw "$(Split-Path -Leaf $File) needs $Dll, which is not in the package"
        }
    }
}

$Zip = Join-Path $Out "$Name.zip"
if (Test-Path $Zip) { Remove-Item $Zip }
Compress-Archive -Path $Dist -DestinationPath $Zip
Write-Host "$Dist"
Write-Host "$Zip"
Write-Host "frametane.exe SHA-256: $((Get-FileHash $Exe).Hash.ToLower())"
