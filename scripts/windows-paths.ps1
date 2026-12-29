# Flags that keep the folders of the machine that builds, user name included,
# out of the binaries. Dot-sourced by the scripts that build one.
$FrametaneRoot = Split-Path -Parent $PSScriptRoot
$CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$PathFlags = @(
    "--remap-path-prefix=$CargoHome=cargo",
    "--remap-path-prefix=$FrametaneRoot=frametane",
    '-Clink-arg=/PDBALTPATH:%_PDB%'
) | ForEach-Object { "'$_'" }
# Added to the flags of .cargo\config.toml, where RUSTFLAGS would replace them.
$CargoPathArguments = @('--config', "target.x86_64-pc-windows-msvc.rustflags=[$($PathFlags -join ',')]")
# The same for the C and C++ compiled by the crates. Not the folder of cargo:
# some are built through its short name. A final backslash would escape the
# quote.
$env:CL = "/d1trimfile:`"$env:USERPROFILE\\`" /d1trimfile:`"$FrametaneRoot\\`""

# Fails if a file built here still has them.
function Assert-NoLocalPaths([string[]]$Files) {
    foreach ($File in $Files) {
        $Bytes = [IO.File]::ReadAllBytes($File)
        foreach ($Encoding in [Text.Encoding]::GetEncoding(28591), [Text.Encoding]::Unicode) {
            $Text = $Encoding.GetString($Bytes)
            foreach ($Folder in $env:USERPROFILE, $FrametaneRoot) {
                foreach ($Form in $Folder, $Folder.Replace('\', '/'), $Folder.Replace('\', '\\')) {
                    $At = $Text.IndexOf($Form, [StringComparison]::OrdinalIgnoreCase)
                    if ($At -ge 0) {
                        $Around = $Text.Substring($At, [Math]::Min(160, $Text.Length - $At)) -replace '[^\x20-\x7e]', '.'
                        throw "$(Split-Path -Leaf $File) has a local path in it: $Around"
                    }
                }
            }
        }
    }
}
