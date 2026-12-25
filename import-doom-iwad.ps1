param(
    [Parameter(Mandatory = $true)]
    [string]$WadPath,
    [string]$DiskImagePath = 'target\virtio-blk.img',
    [string]$DestinationName
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path

$wad = Resolve-Path -LiteralPath $WadPath
if (-not (Test-Path -LiteralPath $wad.Path -PathType Leaf)) {
    throw "-WadPath must point to an IWAD file, not a directory: $($wad.Path)"
}

$diskCandidate = if ([System.IO.Path]::IsPathRooted($DiskImagePath)) {
    $DiskImagePath
} else {
    Join-Path $root $DiskImagePath
}
$disk = Resolve-Path -LiteralPath $diskCandidate

$cargoArguments = @(
    '+stable-x86_64-pc-windows-gnu',
    'run',
    '--quiet',
    '--features',
    'host-tools',
    '--target',
    'x86_64-pc-windows-gnu',
    '--bin',
    'import-doom-iwad',
    '--',
    $disk.Path,
    $wad.Path
)
if (-not [string]::IsNullOrWhiteSpace($DestinationName)) {
    $cargoArguments += $DestinationName
}

& cargo @cargoArguments
if ($LASTEXITCODE -ne 0) {
    throw "IWAD import failed with exit code $LASTEXITCODE"
}
