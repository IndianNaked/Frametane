# Points cargo at the dependencies of setup-windows.ps1. Dot-source it in the
# shell used to build:
#   . .\scripts\windows-env.ps1
$VenturiDeps = Join-Path (Split-Path -Parent $PSScriptRoot) '.windows-deps'
if (-not (Test-Path (Join-Path $VenturiDeps 'ffmpeg\.stamp'))) {
    throw 'Run scripts\setup-windows.ps1 first'
}
$env:FFMPEG_DIR = Join-Path $VenturiDeps 'ffmpeg'
# egui needs a newer Rust than BUILDING.md's minimum; pinned so that builds
# are reproducible, without changing rustup's default.
$env:RUSTUP_TOOLCHAIN = '1.100.1-x86_64-pc-windows-msvc'
$env:LIBCLANG_PATH = Join-Path $VenturiDeps 'libclang'
$env:VENTURI_SVPFLOW_DIR = Join-Path $VenturiDeps 'svpflow'
# The FFmpeg DLLs for `cargo run` and `cargo test`, and ffmpeg.exe for the
# tests that generate clips; ahead of any other FFmpeg installed.
$VenturiBin = Join-Path $env:FFMPEG_DIR 'bin'
if (($env:PATH -split ';')[0] -ne $VenturiBin) {
    $env:PATH = "$VenturiBin;$env:PATH"
}
