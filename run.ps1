$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
& (Join-Path $root 'build.ps1')
if ($LASTEXITCODE -ne 0) {
    throw "Build step failed with exit code $LASTEXITCODE"
}

$qemuCommand = Get-Command 'qemu-system-x86_64' -ErrorAction SilentlyContinue
if ($qemuCommand) {
    $qemuPath = $qemuCommand.Source
} else {
    $qemuPath = Join-Path $env:ProgramFiles 'qemu\qemu-system-x86_64.exe'
}

if (-not (Test-Path $qemuPath)) {
    throw 'QEMU was not found. Install QEMU or add qemu-system-x86_64.exe to PATH.'
}

$firmwareDirectory = Join-Path $env:ProgramFiles 'qemu\share'
$firmwareCodePath = Join-Path $firmwareDirectory 'edk2-x86_64-code.fd'
$firmwareVarsTemplatePath = Join-Path $firmwareDirectory 'edk2-i386-vars.fd'
if (-not (Test-Path $firmwareCodePath)) {
    throw "QEMU UEFI firmware code was not found at $firmwareCodePath"
}
if (-not (Test-Path $firmwareVarsTemplatePath)) {
    throw "QEMU UEFI firmware variables template was not found at $firmwareVarsTemplatePath"
}

$firmwareVarsPath = Join-Path $root 'target\edk2-vars.fd'
Copy-Item -LiteralPath $firmwareVarsTemplatePath -Destination $firmwareVarsPath -Force
$virtioDiskPath = Join-Path $root 'target\virtio-blk.img'
if (-not (Test-Path -LiteralPath $virtioDiskPath)) {
    $diskStream = [System.IO.File]::Open(
        $virtioDiskPath,
        [System.IO.FileMode]::CreateNew,
        [System.IO.FileAccess]::Write,
        [System.IO.FileShare]::None
    )
    try {
        $diskStream.SetLength(64MB)
    } finally {
        $diskStream.Dispose()
    }
}

Set-Location $root
& $qemuPath `
    -machine q35 `
    -m 256M `
    -drive "if=pflash,format=raw,unit=0,file=$firmwareCodePath,readonly=on" `
    -drive "if=pflash,format=raw,unit=1,file=$firmwareVarsPath" `
    -drive 'if=none,id=esp,format=raw,file=fat:rw:target\esp' `
    -drive "if=none,id=virtio0,format=raw,file=$virtioDiskPath" `
    -audiodev driver=dsound,id=audio0 `
    -device intel-hda,id=hda0 `
    -device hda-output,audiodev=audio0 `
    -device qemu-xhci,id=xhci `
    -device usb-storage,bus=xhci.0,drive=esp `
    -device virtio-blk-pci,disable-legacy=on,drive=virtio0 `
    -serial stdio `
    -monitor none `
    -display gtk `
    -no-reboot
