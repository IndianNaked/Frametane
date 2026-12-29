# Downloads the pinned Windows build dependencies into .windows-deps:
#   - FFmpeg shared libraries, headers and MSVC import libraries (GPL build,
#     with libx264, librubberband, AMF, NVENC and Vulkan video)
#   - libclang, for ffmpeg-sys-next's bindgen
#   - Open-SVPFlow, the library of the motion blur, built here from source
# Needs no administrator rights. Rust and the Visual Studio C++ build tools
# are expected to be installed already.
#
# Usage: powershell -ExecutionPolicy Bypass -File scripts\setup-windows.ps1
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Deps = Join-Path (Split-Path -Parent $PSScriptRoot) '.windows-deps'

$Packages = @(
    @{
        Name   = 'ffmpeg'
        Id     = 'ffmpeg-9.0.2-full_build-shared'
        Url    = 'https://github.com/GyanD/codexffmpeg/releases/download/9.0.2/ffmpeg-9.0.2-full_build-shared.zip'
        Sha256 = '8d31e162f1616e37aab3fa2db991b97e1b8dbeb1c8465fd81a81be16ff91b328'
        # The archive has a single top-level folder.
        Root   = 'ffmpeg-9.0.2-full_build-shared'
        Check  = 'include\libavcodec\avcodec.h'
    },
    @{
        Name   = 'libclang'
        Id     = 'libclang-18.1.1'
        Url    = 'https://files.pythonhosted.org/packages/0b/2d/3f480b1e1d31eb3d6de5e3ef641954e5c67430d5ac93b7fa7e07589576c7/libclang-18.1.1-py2.py3-none-win_amd64.whl'
        Sha256 = '4dd2d3b82fab35e2bf9ca717d7b63ac990a3519c7e312f19fa8e86dcc712f7fb'
        Root   = 'libclang-18.1.1.data\platlib\clang\native'
        Check  = 'libclang.dll'
    },
    @{
        Name   = 'svpflow-src'
        Id     = 'open-svpflow-0.1.6'
        Url    = 'https://github.com/Z1xus/open-svpflow/archive/badc0de43f58be9468edc98631fef612edfbab27.zip'
        Sha256 = '322dc61ecaa42b58cec456027edbcf31a660135bbfa4dde64b48b18707bbef59'
        Root   = 'open-svpflow-badc0de43f58be9468edc98631fef612edfbab27'
        Check  = 'Cargo.toml'
    }
)

Add-Type -AssemblyName System.IO.Compression.FileSystem
New-Item -ItemType Directory -Force $Deps | Out-Null

foreach ($p in $Packages) {
    $target = Join-Path $Deps $p.Name
    $stamp = Join-Path $target '.stamp'
    if ((Test-Path $stamp) -and ((Get-Content $stamp -Raw).Trim() -eq $p.Id)) {
        Write-Host "$($p.Id): already installed"
        continue
    }
    $archive = Join-Path $Deps "$($p.Id).zip"
    $unpacked = Join-Path $Deps "$($p.Id).tmp"
    Write-Host "$($p.Id): downloading"
    Invoke-WebRequest -UseBasicParsing $p.Url -OutFile $archive
    $hash = (Get-FileHash $archive -Algorithm SHA256).Hash
    if ($hash -ne $p.Sha256) {
        Remove-Item $archive
        throw "$($p.Id): SHA-256 is $hash, expected $($p.Sha256)"
    }
    foreach ($dir in $unpacked, $target) {
        if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
    }
    [IO.Compression.ZipFile]::ExtractToDirectory($archive, $unpacked)
    Move-Item (Join-Path $unpacked $p.Root) $target
    Remove-Item -Recurse -Force $unpacked
    Remove-Item $archive
    if (-not (Test-Path (Join-Path $target $p.Check))) {
        throw "$($p.Id): $($p.Check) is missing from the archive"
    }
    Set-Content $stamp $p.Id
    Write-Host "$($p.Id): installed"
}

$Flow = Join-Path $Deps 'svpflow'
$Stamp = Join-Path $Flow '.stamp'
# The suffix changes with the way it is built.
$Id = 'open-svpflow-0.1.6-2'
if ((Test-Path $Stamp) -and ((Get-Content $Stamp -Raw).Trim() -eq $Id)) {
    Write-Host "${Id}: already built"
    return
}
Write-Host "${Id}: building"
. (Join-Path $PSScriptRoot 'windows-env.ps1')
. (Join-Path $PSScriptRoot 'windows-paths.ps1')
$Source = Join-Path $Deps 'svpflow-src'
$Target = Join-Path $Source 'target'
Push-Location $Source
try {
    # cargo reports progress on stderr, which is not an error.
    $ErrorActionPreference = 'Continue'
    & cargo build @CargoPathArguments --release --locked --target-dir $Target -p svpflow-capi -p svpflow1 -p svpflow2
    $ErrorActionPreference = 'Stop'
    if ($LASTEXITCODE -ne 0) { throw "${Id}: cargo failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}
New-Item -ItemType Directory -Force $Flow | Out-Null
foreach ($dll in 'open_svpflow.dll', 'svpflow1_vs.dll', 'svpflow2_vs.dll') {
    $Built = Join-Path $Target "release\$dll"
    Assert-NoLocalPaths $Built
    Copy-Item $Built $Flow
}
Copy-Item (Join-Path $Source 'LICENSE') $Flow
Remove-Item -Recurse -Force $Target
Set-Content $Stamp $Id
Write-Host "${Id}: built"
