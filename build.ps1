param([string[]]$KernelFeatures = @())

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

function Add-NewcEntry {
    param(
        [System.IO.BinaryWriter]$Writer,
        [string]$Path,
        [uint32]$Mode,
        [byte[]]$Data
    )

    $name = [System.Text.Encoding]::ASCII.GetBytes($Path + [char]0)
    $fields = @(
        [uint32]1,
        $Mode,
        [uint32]0,
        [uint32]0,
        [uint32]1,
        [uint32]0,
        [uint32]$Data.Length,
        [uint32]0,
        [uint32]0,
        [uint32]0,
        [uint32]0,
        [uint32]$name.Length,
        [uint32]0
    )
    $header = '070701' + (($fields | ForEach-Object {
        ([uint32]$_).ToString('x8', [System.Globalization.CultureInfo]::InvariantCulture)
    }) -join '')
    $headerBytes = [System.Text.Encoding]::ASCII.GetBytes($header)
    if ($headerBytes.Length -ne 110) {
        throw 'Could not encode a valid newc header'
    }

    $Writer.Write($headerBytes)
    $Writer.Write($name)
    while (($Writer.BaseStream.Position % 4) -ne 0) {
        $Writer.Write([byte]0)
    }
    if ($Data.Length -gt 0) {
        $Writer.Write($Data)
    }
    while (($Writer.BaseStream.Position % 4) -ne 0) {
        $Writer.Write([byte]0)
    }
}

$limineVersion = '12.11.1'
$limineSha256 = '27773b8b974f6ab55d7be5bd15a6914fe70a91f0c56858ca0cbe76c590b60a22'
$toolsPath = Join-Path $root '.tools'
$archivePath = Join-Path $toolsPath "limine-binary-$limineVersion.zip"
$liminePath = Join-Path $toolsPath "limine-$limineVersion\limine-binary"
$efiPath = Join-Path $liminePath 'BOOTX64.EFI'

New-Item -ItemType Directory -Force -Path $toolsPath | Out-Null

if (-not (Test-Path $archivePath)) {
    Invoke-WebRequest `
        -Uri "https://github.com/Limine-Bootloader/Limine/releases/download/v$limineVersion/limine-binary.zip" `
        -OutFile $archivePath
}

$actualHash = (Get-FileHash $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
if ($actualHash -ne $limineSha256) {
    throw "Limine archive checksum mismatch: expected $limineSha256, got $actualHash"
}

$extractPath = Join-Path $toolsPath "limine-$limineVersion"
Expand-Archive -LiteralPath $archivePath -DestinationPath $extractPath -Force

$kernelBuildArguments = @('+stable-x86_64-pc-windows-gnu', 'build', '--release', '--target', 'x86_64-unknown-none')
if ($KernelFeatures.Count -gt 0) {
    $kernelBuildArguments += @('--features', ($KernelFeatures -join ','))
}
& cargo @kernelBuildArguments
if ($LASTEXITCODE -ne 0) {
    throw "Kernel build failed with exit code $LASTEXITCODE"
}

$userlandPath = Join-Path $root 'userland'
$userlandTargetPath = Join-Path $root 'target\userland'
$userlandReleasePath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release'
Push-Location $userlandPath
try {
    cargo +stable-x86_64-pc-windows-gnu build --release --target-dir $userlandTargetPath
    if ($LASTEXITCODE -ne 0) {
        throw "User program build failed with exit code $LASTEXITCODE"
    }

    $runtimeObjectPath = Join-Path $userlandReleasePath 'hello-runtime.o'
    $runtimeLibraryPath = Join-Path $userlandReleasePath 'libhello_runtime.so'
    $rustcSysroot = (& rustc --print sysroot).Trim()
    if ($LASTEXITCODE -ne 0) {
        throw "Could not locate the Rust sysroot (exit code $LASTEXITCODE)"
    }
    $rustcHost = (& rustc -vV | Select-String '^host:').ToString().Split(':', 2)[1].Trim()
    $rustLldPath = Join-Path $rustcSysroot "lib\rustlib\$rustcHost\bin\rust-lld.exe"
    if (-not (Test-Path -LiteralPath $rustLldPath)) {
        throw "The Rust bundled lld linker was not found at $rustLldPath"
    }
    $clangCommand = Get-Command 'clang.exe' -ErrorAction SilentlyContinue
    if ($clangCommand) {
        $clangPath = $clangCommand.Source
    } else {
        $clangPath = Join-Path $env:ProgramFiles 'LLVM\bin\clang.exe'
    }
    if (-not (Test-Path -LiteralPath $clangPath)) {
        throw "Clang was not found at $clangPath. Install LLVM/Clang to build the C runtime smoke test."
    }
    $hadClang = Test-Path Env:CLANG
    $previousClang = $env:CLANG
    $env:CLANG = $clangPath
    try {
        cargo +stable-x86_64-pc-windows-gnu rustc --release --bin hello-cruntime --features c-runtime-smoke `
            --target x86_64-unknown-none --target-dir $userlandTargetPath
        if ($LASTEXITCODE -ne 0) {
            throw "C runtime smoke program build/link failed with exit code $LASTEXITCODE"
        }
    } finally {
        if ($hadClang) {
            $env:CLANG = $previousClang
        } else {
            Remove-Item Env:CLANG
        }
    }

    cargo +stable-x86_64-pc-windows-gnu rustc --release --bin hello-doom --features doom-engine `
        --target x86_64-unknown-none --target-dir $userlandTargetPath
    if ($LASTEXITCODE -ne 0) {
        throw "Doom engine build/link failed with exit code $LASTEXITCODE"
    }

    & rustc `
        --edition=2024 `
        --target x86_64-unknown-none `
        --crate-type lib `
        --emit=obj `
        -C opt-level=3 `
        -C debuginfo=0 `
        -C panic=abort `
        -C overflow-checks=off `
        -C relocation-model=pic `
        -C code-model=small `
        -C no-redzone=yes `
        -o $runtimeObjectPath `
        (Join-Path $userlandPath 'dynamic\hello-runtime.rs')
    if ($LASTEXITCODE -ne 0) {
        throw "Shared Rust library object build failed with exit code $LASTEXITCODE"
    }
    & $rustLldPath `
        -flavor gnu `
        -shared `
        -soname libhello_runtime.so `
        --gc-sections `
        -T (Join-Path $userlandPath 'build\linker-pie.ld') `
        --version-script (Join-Path $userlandPath 'dynamic\hello-runtime.map') `
        --no-undefined `
        -z max-page-size=0x1000 `
        -o $runtimeLibraryPath `
        $runtimeObjectPath
    if ($LASTEXITCODE -ne 0) {
        throw "Shared Rust library link failed with exit code $LASTEXITCODE"
    }

    $hadRustFlags = Test-Path Env:RUSTFLAGS
    $previousRustFlags = $env:RUSTFLAGS
    $linkerScriptHash = (Get-FileHash (Join-Path $userlandPath 'build\linker-pie.ld') -Algorithm SHA256).Hash.Substring(0, 16).ToLowerInvariant()
    $env:RUSTFLAGS = '-C code-model=small -C relocation-model=pic -C no-redzone=yes -C link-arg=-Tbuild/linker-pie.ld -C link-arg=-z -C link-arg=max-page-size=0x1000'
    try {
        cargo +stable-x86_64-pc-windows-gnu rustc --release --bin hello-pie --target-dir $userlandTargetPath -- `
            -C code-model=small `
            -C relocation-model=pic `
            -C lto=off `
            -C "metadata=$linkerScriptHash" `
            -C link-arg=-pie `
            -C link-arg=--no-dynamic-linker
        if ($LASTEXITCODE -ne 0) {
            throw "PIE user program build failed with exit code $LASTEXITCODE"
        }
        cargo +stable-x86_64-pc-windows-gnu rustc --release --bin hello-dynlink --features dynamic-link-smoke `
            --target-dir $userlandTargetPath -- `
            -C code-model=small `
            -C relocation-model=pic `
            -C lto=off `
            -C "metadata=$linkerScriptHash" `
            -C link-arg=-pie `
            -C link-arg=--no-dynamic-linker `
            -L "native=$userlandReleasePath" `
            -l dylib=hello_runtime
        if ($LASTEXITCODE -ne 0) {
            throw "Dynamic-link smoke program build failed with exit code $LASTEXITCODE"
        }
    } finally {
        if ($hadRustFlags) {
            $env:RUSTFLAGS = $previousRustFlags
        } else {
            Remove-Item Env:RUSTFLAGS
        }
    }
} finally {
    Pop-Location
}

$userProgramPath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release\hello-user'
if (-not (Test-Path $userProgramPath)) {
    throw "User ELF was not produced at $userProgramPath"
}
$secondUserProgramPath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release\hello-second'
if (-not (Test-Path $secondUserProgramPath)) {
    throw "Second user ELF was not produced at $secondUserProgramPath"
}
$filesystemTestProgramPath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release\hello-fs'
if (-not (Test-Path $filesystemTestProgramPath)) {
    throw "Filesystem test ELF was not produced at $filesystemTestProgramPath"
}
$heapTestProgramPath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release\hello-heap'
if (-not (Test-Path $heapTestProgramPath)) {
    throw "User heap test ELF was not produced at $heapTestProgramPath"
}
$cRuntimeTestProgramPath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release\hello-cruntime'
if (-not (Test-Path $cRuntimeTestProgramPath)) {
    throw "C runtime test ELF was not produced at $cRuntimeTestProgramPath"
}
$inputTestProgramPath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release\hello-input'
if (-not (Test-Path $inputTestProgramPath)) {
    throw "Input test ELF was not produced at $inputTestProgramPath"
}
$doomPlatformTestProgramPath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release\hello-doom-platform'
if (-not (Test-Path $doomPlatformTestProgramPath)) {
    throw "Doom platform test ELF was not produced at $doomPlatformTestProgramPath"
}
$doomBackendTestProgramPath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release\hello-doom-backend'
if (-not (Test-Path $doomBackendTestProgramPath)) {
    throw "Doom backend test ELF was not produced at $doomBackendTestProgramPath"
}
$doomProgramPath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release\hello-doom'
if (-not (Test-Path $doomProgramPath)) {
    throw "Doom engine ELF was not produced at $doomProgramPath"
}
$networkTestProgramPath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release\hello-net'
if (-not (Test-Path $networkTestProgramPath)) {
    throw "Network test ELF was not produced at $networkTestProgramPath"
}
$graphicsTestProgramPath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release\hello-graphics'
if (-not (Test-Path $graphicsTestProgramPath)) {
    throw "Graphics test ELF was not produced at $graphicsTestProgramPath"
}
$pieTestProgramPath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release\hello-pie'
if (-not (Test-Path $pieTestProgramPath)) {
    throw "PIE test ELF was not produced at $pieTestProgramPath"
}
$dynamicTestProgramPath = Join-Path $userlandTargetPath 'x86_64-unknown-none\release\hello-dynlink'
if (-not (Test-Path $dynamicTestProgramPath)) {
    throw "Dynamic-link test ELF was not produced at $dynamicTestProgramPath"
}
if (-not (Test-Path $runtimeLibraryPath)) {
    throw "Shared Rust library was not produced at $runtimeLibraryPath"
}

$espPath = Join-Path $root 'target\esp'
$efiBootPath = Join-Path $espPath 'EFI\BOOT'
New-Item -ItemType Directory -Force -Path $efiBootPath | Out-Null
Copy-Item -LiteralPath $efiPath -Destination (Join-Path $efiBootPath 'BOOTX64.EFI') -Force
Copy-Item -LiteralPath (Join-Path $root 'limine.conf') -Destination $espPath -Force
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $espPath 'POTOS-LICENSE.txt') -Force
Copy-Item `
    -LiteralPath (Join-Path $root 'THIRD_PARTY_NOTICES.md') `
    -Destination (Join-Path $espPath 'THIRD-PARTY-NOTICES.md') `
    -Force
Copy-Item `
    -LiteralPath (Join-Path $root 'third_party\doomgeneric\LICENSE') `
    -Destination (Join-Path $espPath 'DOOM-LICENSE.txt') `
    -Force
Copy-Item `
    -LiteralPath (Join-Path $root 'third_party\doomgeneric\README.TXT') `
    -Destination (Join-Path $espPath 'DOOM-README.TXT') `
    -Force
Copy-Item `
    -LiteralPath (Join-Path $root 'assets\fonts\OFL-IBM-Plex-Mono.txt') `
    -Destination (Join-Path $espPath 'FONT-OFL.txt') `
    -Force
Copy-Item `
    -LiteralPath (Join-Path $liminePath 'LICENSE') `
    -Destination (Join-Path $espPath 'LIMINE-LICENSE.txt') `
    -Force
Copy-Item `
    -LiteralPath (Join-Path $liminePath '3RDPARTY.md') `
    -Destination (Join-Path $espPath 'LIMINE-3RDPARTY.md') `
    -Force
Copy-Item `
    -LiteralPath (Join-Path $root 'target\x86_64-unknown-none\release\os-kernel') `
    -Destination (Join-Path $espPath 'kernel.elf') `
    -Force

$initramfsPath = Join-Path $espPath 'initramfs.cpio'
$initramfsStream = [System.IO.File]::Open(
    $initramfsPath,
    [System.IO.FileMode]::Create,
    [System.IO.FileAccess]::Write,
    [System.IO.FileShare]::None
)
$initramfsWriter = [System.IO.BinaryWriter]::new($initramfsStream)
try {
    $userProgramBytes = [System.IO.File]::ReadAllBytes($userProgramPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'bin/hello-user.elf' -Mode 0x81A4 -Data $userProgramBytes
    $secondUserProgramBytes = [System.IO.File]::ReadAllBytes($secondUserProgramPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'bin/hello-second.elf' -Mode 0x81A4 -Data $secondUserProgramBytes
    $filesystemTestProgramBytes = [System.IO.File]::ReadAllBytes($filesystemTestProgramPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'bin/hello-fs.elf' -Mode 0x81A4 -Data $filesystemTestProgramBytes
    $heapTestProgramBytes = [System.IO.File]::ReadAllBytes($heapTestProgramPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'bin/hello-heap.elf' -Mode 0x81A4 -Data $heapTestProgramBytes
    $cRuntimeTestProgramBytes = [System.IO.File]::ReadAllBytes($cRuntimeTestProgramPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'bin/hello-cruntime.elf' -Mode 0x81A4 -Data $cRuntimeTestProgramBytes
    $inputTestProgramBytes = [System.IO.File]::ReadAllBytes($inputTestProgramPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'bin/hello-input.elf' -Mode 0x81A4 -Data $inputTestProgramBytes
    $doomPlatformTestProgramBytes = [System.IO.File]::ReadAllBytes($doomPlatformTestProgramPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'bin/hello-doom-platform.elf' -Mode 0x81A4 -Data $doomPlatformTestProgramBytes
    $doomBackendTestProgramBytes = [System.IO.File]::ReadAllBytes($doomBackendTestProgramPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'bin/hello-doom-backend.elf' -Mode 0x81A4 -Data $doomBackendTestProgramBytes
    $doomProgramBytes = [System.IO.File]::ReadAllBytes($doomProgramPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'bin/hello-doom.elf' -Mode 0x81A4 -Data $doomProgramBytes
    $networkTestProgramBytes = [System.IO.File]::ReadAllBytes($networkTestProgramPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'bin/hello-net.elf' -Mode 0x81A4 -Data $networkTestProgramBytes
    $graphicsTestProgramBytes = [System.IO.File]::ReadAllBytes($graphicsTestProgramPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'bin/hello-graphics.elf' -Mode 0x81A4 -Data $graphicsTestProgramBytes
    $pieTestProgramBytes = [System.IO.File]::ReadAllBytes($pieTestProgramPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'bin/hello-pie.elf' -Mode 0x81A4 -Data $pieTestProgramBytes
    $dynamicTestProgramBytes = [System.IO.File]::ReadAllBytes($dynamicTestProgramPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'bin/hello-dynlink.elf' -Mode 0x81A4 -Data $dynamicTestProgramBytes
    $runtimeLibraryBytes = [System.IO.File]::ReadAllBytes($runtimeLibraryPath)
    Add-NewcEntry -Writer $initramfsWriter -Path 'lib/libhello_runtime.so' -Mode 0x81A4 -Data $runtimeLibraryBytes
    Add-NewcEntry -Writer $initramfsWriter -Path 'TRAILER!!!' -Mode 0 -Data ([byte[]]@())
} finally {
    $initramfsWriter.Dispose()
}

Write-Output "Kernel and UEFI boot files are ready in $espPath"
