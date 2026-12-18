# SPDX-License-Identifier: GPL-3.0-or-later
# Check the Windows build inputs without running any project build script.
$ErrorActionPreference = 'Stop'
$registry = 'registry+https://github.com/rust-lang/crates.io-index'
function Get-RegistryPins([string]$Path) {
    $pins = @{}
    foreach ($package in ((Get-Content -Raw -LiteralPath $Path) -split '(?m)^\[\[package\]\]\s*$')) {
        if ($package -notmatch '(?m)^source = ') { continue }
        if ($package -notmatch '(?m)^name = "([\w-]+)"\r?\nversion = "([0-9a-zA-Z.+-]+)"\r?\nsource = "([^"]+)"\r?\nchecksum = "([0-9a-f]{64})"\r?$') {
            throw "Unknown lock format in $Path"
        }
        $key = "$($Matches[1])-$($Matches[2])"
        if ($Matches[3] -cne $registry -or $pins.ContainsKey($key)) { throw "Illegal or ambiguous source for $key" }
        $pins[$key] = $Matches[4]
    }
    return $pins
}
function Confirm-LocalDigest([string]$Path, [string]$Digest) {
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Digest) {
        throw "Input digest changed at $Path"
    }
}
$stock = Get-RegistryPins "$PSScriptRoot\..\Cargo.lock"
$engine = Get-RegistryPins "$PSScriptRoot\..\..\Cargo.lock"
$local = Get-RegistryPins "$PSScriptRoot\Cargo.lock"
foreach ($key in $local.Keys) {
    if ($local[$key] -ne $stock[$key] -and $local[$key] -ne $engine[$key]) {
        throw "Dependency outside both pinned workspaces: $key"
    }
}
$metadata = cargo +1.98.1 metadata --manifest-path "$PSScriptRoot\Cargo.toml" --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw 'Unable to resolve the offline Windows graph' }
$resolved = ($metadata | ConvertFrom-Json).packages
$localNames = @($resolved | Where-Object { !$_.source } | ForEach-Object { $_.name } | Sort-Object)
if (($localNames -join ',') -cne 'jjamppong-rdna-launcher,larp-ui,larp-ui-d3d12') { throw 'Unexpected local crate' }
$count = 0
foreach ($pkg in $resolved) {
    if (!$pkg.source) { continue }
    $key = "$($pkg.name)-$($pkg.version)"
    if ($pkg.source -cne $registry -or !$local.ContainsKey($key)) { throw "Unpinned input $key" }
    $src = (Get-Item -LiteralPath $pkg.manifest_path).Directory
    if ($src.Name -cne $key -or $src.Parent.Parent.Name -cne 'src') { throw "Unexpected Cargo directory for $key" }
    $archive = Join-Path $src.Parent.Parent.Parent.FullName "cache\$($src.Parent.Name)\$key.crate"
    Confirm-LocalDigest $archive $local[$key]
    $count++
}
$dxil = "$PSScriptRoot\..\crates\larp-ui-d3d12\dxil"
$files = @{}
foreach ($line in Get-Content -LiteralPath "$dxil\SHA256SUMS") {
    if ($line -notmatch '^([0-9a-f]{64})  (\w+\.(dxil|rootsig))$') { throw 'Invalid UI manifest' }
    $files.Add($Matches[2], $Matches[1])
    Confirm-LocalDigest "$dxil\$($Matches[2])" $Matches[1]
}
if ($count -ne 47 -or $files.Count -ne 9) { throw 'Review the changed set of Windows inputs' }
"Verified $count Windows archives, $($files.Count) UI resources and $($local.Count) registry lock entries offline."
