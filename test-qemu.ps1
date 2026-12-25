param(
    [switch]$OnlyVirtioNet,
    [switch]$OnlyCRuntime,
    [switch]$OnlyFilesystem
)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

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

$qemuDirectory = Split-Path -Parent $qemuPath
$qemuParentDirectory = Split-Path -Parent $qemuDirectory
$firmwareDirectories = @(
    (Join-Path $qemuDirectory 'share'),
    (Join-Path $qemuDirectory 'share\qemu'),
    (Join-Path $qemuParentDirectory 'share'),
    (Join-Path $qemuParentDirectory 'share\qemu'),
    (Join-Path $env:ProgramFiles 'qemu\share'),
    (Join-Path $env:ProgramFiles 'qemu\share\qemu')
) | Select-Object -Unique
$firmwareDirectory = $firmwareDirectories | Where-Object {
    (Test-Path -LiteralPath (Join-Path $_ 'edk2-x86_64-code.fd') -PathType Leaf) -and
    (Test-Path -LiteralPath (Join-Path $_ 'edk2-i386-vars.fd') -PathType Leaf)
} | Select-Object -First 1
if (-not $firmwareDirectory) {
    throw "QEMU UEFI firmware files were not found. Searched: $($firmwareDirectories -join '; ')"
}
$firmwareCodePath = Join-Path $firmwareDirectory 'edk2-x86_64-code.fd'
$firmwareVarsTemplatePath = Join-Path $firmwareDirectory 'edk2-i386-vars.fd'

function Start-QemuSession {
    param(
        [bool]$DisableVideo,
        [string]$Cpu,
        [int]$CpuCount = 4,
        [string]$DiskPath,
        [switch]$CaptureAudio,
        [string]$NetworkBackend
    )

    $serialPort = Get-Random -Minimum 40000 -Maximum 49000
    $monitorPort = $serialPort + 1
    $varsPath = Join-Path $root "target\qemu-test-vars-$serialPort.fd"
    $stdoutPath = Join-Path $root "target\qemu-test-out-$serialPort.log"
    $stderrPath = Join-Path $root "target\qemu-test-err-$serialPort.log"
    $audioCapturePath = $null
    $audioDevice = 'driver=none,id=audio0'
    if ($CaptureAudio) {
        $audioCapturePath = Join-Path $root "target\qemu-test-audio-$serialPort.wav"
        $audioDevice = "`"driver=wav,id=audio0,path=$audioCapturePath,out.frequency=48000,out.channels=2,out.format=s16`""
    }
    $ownsDisk = [string]::IsNullOrWhiteSpace($DiskPath)
    if ($ownsDisk) {
        $DiskPath = Join-Path $root "target\qemu-test-disk-$serialPort.img"
    } elseif (-not (Test-Path -LiteralPath $DiskPath)) {
        throw "The requested QEMU disk does not exist: $DiskPath"
    }

    Copy-Item -LiteralPath $firmwareVarsTemplatePath -Destination $varsPath -Force
    if ($ownsDisk) {
        $diskStream = [System.IO.File]::Open(
            $DiskPath,
            [System.IO.FileMode]::CreateNew,
            [System.IO.FileAccess]::Write,
            [System.IO.FileShare]::None
        )
        try {
            $diskStream.SetLength(8MB)
        } finally {
            $diskStream.Dispose()
        }
    }

    $arguments = @(
        '-machine', 'q35',
        '-cpu', $Cpu,
        '-smp', "$CpuCount",
        '-m', '256M',
        '-drive', "`"if=pflash,format=raw,unit=0,file=$firmwareCodePath,readonly=on`"",
        '-drive', "`"if=pflash,format=raw,unit=1,file=$varsPath`"",
        '-drive', 'if=none,id=esp,format=raw,file=fat:rw:target\esp',
        '-drive', "`"if=none,id=virtio0,format=raw,file=$DiskPath`"",
        '-device', 'qemu-xhci,id=xhci',
        '-audiodev', $audioDevice,
        '-device', 'intel-hda,id=hda0',
        '-device', 'hda-output,audiodev=audio0',
        '-device', 'usb-storage,bus=xhci.0,drive=esp',
        '-device', 'virtio-blk-pci,disable-legacy=on,drive=virtio0',
        '-serial', "tcp:127.0.0.1:$serialPort,server=on,wait=off",
        '-monitor', "tcp:127.0.0.1:$monitorPort,server=on,wait=off",
        '-display', 'none',
        '-no-reboot'
    )
    if (-not [string]::IsNullOrWhiteSpace($NetworkBackend)) {
        $arguments += @(
            '-netdev', $NetworkBackend,
            '-device', 'virtio-net-pci,disable-legacy=on,netdev=net0'
        )
    }
    if ($DisableVideo) {
        $arguments += @('-vga', 'none')
    }

    $process = Start-Process `
        -FilePath $qemuPath `
        -ArgumentList $arguments `
        -PassThru `
        -WindowStyle Hidden `
        -RedirectStandardOutput $stdoutPath `
        -RedirectStandardError $stderrPath

    $serialClient = $null
    $monitorClient = $null
    try {
        for ($attempt = 0; $attempt -lt 20 -and $null -eq $serialClient; $attempt++) {
            Start-Sleep -Seconds 1
            try {
                $candidate = New-Object System.Net.Sockets.TcpClient
                $candidate.Connect('127.0.0.1', $serialPort)
                $serialClient = $candidate
            } catch {
                if ($null -ne $candidate) {
                    $candidate.Dispose()
                }
            }
        }
        if ($null -eq $serialClient) {
            throw 'Could not connect to QEMU serial console'
        }

        $monitorClient = New-Object System.Net.Sockets.TcpClient
        $monitorClient.Connect('127.0.0.1', $monitorPort)
        $sessionFiles = @($varsPath, $stdoutPath, $stderrPath)
        if ($null -ne $audioCapturePath) {
            $sessionFiles += $audioCapturePath
        }
        if ($ownsDisk) {
            $sessionFiles += $DiskPath
        }
        return @{
            Process = $process
            SerialClient = $serialClient
            MonitorClient = $monitorClient
            SerialStream = $serialClient.GetStream()
            MonitorStream = $monitorClient.GetStream()
            Output = New-Object System.Text.StringBuilder
            Files = $sessionFiles
            AudioCapturePath = $audioCapturePath
        }
    } catch {
        if ($null -ne $serialClient) {
            $serialClient.Dispose()
        }
        if ($null -ne $monitorClient) {
            $monitorClient.Dispose()
        }
        if (-not $process.HasExited) {
            Stop-Process -Id $process.Id
            $process.WaitForExit()
        }
        $filesToRemove = @($varsPath, $stdoutPath, $stderrPath)
        if ($null -ne $audioCapturePath) {
            $filesToRemove += $audioCapturePath
        }
        if ($ownsDisk) {
            $filesToRemove += $DiskPath
        }
        Remove-Item -LiteralPath $filesToRemove -ErrorAction SilentlyContinue
        throw
    }
}

function Read-QemuSerial {
    param($Session, [int]$Milliseconds = 100)

    $buffer = New-Object byte[] 4096
    $deadline = (Get-Date).AddMilliseconds($Milliseconds)
    while ((Get-Date) -lt $deadline) {
        if ($Session.SerialStream.DataAvailable) {
            $count = $Session.SerialStream.Read($buffer, 0, $buffer.Length)
            if ($count -gt 0) {
                [void]$Session.Output.Append([System.Text.Encoding]::ASCII.GetString($buffer, 0, $count))
            }
        } else {
            Start-Sleep -Milliseconds 20
        }
    }
}

function Wait-QemuText {
    param($Session, [string]$Text, [int]$TimeoutSeconds = 20, [int]$StartIndex = 0)

    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        Read-QemuSerial -Session $Session -Milliseconds 100
        $output = $Session.Output.ToString()
        if ($output.Length -ge $StartIndex) {
            $outputTail = $output.Substring($StartIndex)
            $normalizedTail = [regex]::Replace($outputTail, 'ELF program: [^\r\n]*\r?\n', '')
            if ($outputTail.Contains($Text) -or $normalizedTail.Contains($Text)) {
                return
            }
        }
        if ($Session.Process.HasExited) {
            $stderr = ''
            if (Test-Path $Session.Files[2]) {
                $stderr = Get-Content -LiteralPath $Session.Files[2] -Raw
            }
            throw "QEMU exited before serial output contained: $Text`n$($Session.Output.ToString())`nQEMU stderr:`n$stderr"
        }
    }
    $stderr = ''
    if (Test-Path $Session.Files[2]) {
        $stderr = Get-Content -LiteralPath $Session.Files[2] -Raw
    }
    throw "Timed out waiting for QEMU serial output: $Text`n$($Session.Output.ToString())`nQEMU stderr:`n$stderr"
}

function Wait-QemuTextCount {
    param($Session, [string]$Text, [int]$Count, [int]$TimeoutSeconds = 20)

    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        Read-QemuSerial -Session $Session -Milliseconds 100
        $output = [regex]::Replace(
            $Session.Output.ToString(),
            'ELF program: [^\r\n]*\r?\n',
            ''
        )
        if ([regex]::Matches($output, [regex]::Escape($Text)).Count -ge $Count) {
            return
        }
        if ($Session.Process.HasExited) {
            $stderr = ''
            if (Test-Path $Session.Files[2]) {
                $stderr = Get-Content -LiteralPath $Session.Files[2] -Raw
            }
            throw "QEMU exited before serial output contained $Count occurrences of: $Text`n$output`nQEMU stderr:`n$stderr"
        }
    }
    $stderr = ''
    if (Test-Path $Session.Files[2]) {
        $stderr = Get-Content -LiteralPath $Session.Files[2] -Raw
    }
    throw "Timed out waiting for $Count occurrences of: $Text`n$($Session.Output.ToString())`nQEMU stderr:`n$stderr"
}

function Wait-QemuTlbShootdowns {
    param($Session)

    Wait-QemuText -Session $Session -Text 'Paging: remote TLB shootdowns acknowledged'
    $output = [regex]::Replace(
        $Session.Output.ToString(),
        'ELF program: [^\r\n]*\r?\n',
        ''
    )
    $counts = [regex]::Match($output, 'requests=(\d+) acknowledgements=(\d+)')
    if (-not $counts.Success -or
        [int64]$counts.Groups[1].Value -le 0 -or
        [int64]$counts.Groups[2].Value -lt [int64]$counts.Groups[1].Value) {
        throw 'Remote TLB shootdown request/acknowledgement counts were not reported'
    }
}

function Send-QemuSerial {
    param($Session, [string]$Text)

    $bytes = [System.Text.Encoding]::ASCII.GetBytes($Text)
    $Session.SerialStream.Write($bytes, 0, $bytes.Length)
}

function Wait-QemuHeapStress {
    param($Session, [int]$ExpectedCpuCount, [int]$TimeoutSeconds = 30)

    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    $taskOutput = ''
    while ((Get-Date) -lt $deadline) {
        $outputStart = $Session.Output.Length
        Send-QemuSerial -Session $Session -Text "tasks`r"
        Wait-QemuText -Session $Session -Text 'os> ' -StartIndex $outputStart
        $taskOutput = $Session.Output.ToString().Substring($outputStart)
        $heapStress = [regex]::Match($taskOutput, 'Heap stress: CPUs=(\d+) failures=(\d+)')
        if ($heapStress.Success -and
            [int]$heapStress.Groups[1].Value -eq $ExpectedCpuCount -and
            [int]$heapStress.Groups[2].Value -eq 0) {
            return $taskOutput
        }
        Start-Sleep -Milliseconds 100
    }

    throw "Per-CPU heap stress did not complete successfully`n$taskOutput"
}

function Send-QemuMonitor {
    param($Session, [string]$Command)

    $bytes = [System.Text.Encoding]::ASCII.GetBytes("$Command`n")
    $Session.MonitorStream.Write($bytes, 0, $bytes.Length)
    Read-QemuSerial -Session $Session -Milliseconds 150
}

function Test-QemuWavCapture {
    param([string]$Path)

    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "QEMU audio capture was not created: $Path"
    }

    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 44) {
        throw "QEMU audio capture is shorter than a WAV header: $Path"
    }

    $riff = [System.Text.Encoding]::ASCII.GetString($bytes, 0, 4)
    $riffLength = [System.BitConverter]::ToUInt32($bytes, 4)
    $wave = [System.Text.Encoding]::ASCII.GetString($bytes, 8, 4)
    $formatTag = [System.BitConverter]::ToUInt16($bytes, 20)
    $channels = [System.BitConverter]::ToUInt16($bytes, 22)
    $sampleRate = [System.BitConverter]::ToUInt32($bytes, 24)
    $bitsPerSample = [System.BitConverter]::ToUInt16($bytes, 34)
    $dataTag = [System.Text.Encoding]::ASCII.GetString($bytes, 36, 4)
    $dataLength = [System.BitConverter]::ToUInt32($bytes, 40)

    if ($riff -ne 'RIFF' -or $wave -ne 'WAVE' -or $dataTag -ne 'data' -or
        $formatTag -ne 1 -or $channels -ne 2 -or $sampleRate -ne 48000 -or
        $bitsPerSample -ne 16) {
        throw "QEMU audio capture has an unexpected WAV/PCM format: $Path"
    }
    $actualDataLength = $bytes.Length - 44
    if ($dataLength -eq 0 -and $riffLength -eq 0 -and $actualDataLength -gt 0) {
        if ($actualDataLength % 4 -ne 0) {
            throw "QEMU audio capture ends with an incomplete stereo PCM frame: $Path"
        }
        [System.Buffer]::BlockCopy(
            [System.BitConverter]::GetBytes([uint32]($bytes.Length - 8)),
            0,
            $bytes,
            4,
            4
        )
        [System.Buffer]::BlockCopy(
            [System.BitConverter]::GetBytes([uint32]$actualDataLength),
            0,
            $bytes,
            40,
            4
        )
        [System.IO.File]::WriteAllBytes($Path, $bytes)
        $dataLength = [uint32]$actualDataLength
        $riffLength = [uint32]($bytes.Length - 8)
    } elseif ($dataLength -ne $actualDataLength -or 44L + $dataLength -gt $bytes.Length) {
        throw "QEMU audio capture has incomplete PCM data (declared=$dataLength bytes, actual=$actualDataLength bytes): $Path"
    }
    if ($riffLength -ne $bytes.Length - 8) {
        throw "QEMU audio capture has an invalid RIFF chunk length: $Path"
    }
    if ($dataLength -lt 16384) {
        throw "QEMU audio capture is shorter than one complete four-buffer ring: $Path"
    }

    $hasNonzeroSample = $false
    for ($index = 44; $index -lt 44 + $dataLength; $index++) {
        if ($bytes[$index] -ne 0) {
            $hasNonzeroSample = $true
            break
        }
    }
    if (-not $hasNonzeroSample) {
        throw "QEMU audio capture contains only silent PCM samples: $Path"
    }

    $ring3ToneFound = $false
    $toneFrames = 192
    $lastToneOffset = 44 + $dataLength - 4 * $toneFrames
    for ($offset = 44; $offset -le $lastToneOffset; $offset += 4) {
        if ([System.BitConverter]::ToInt16($bytes, $offset) -ne 10000 -or
            [System.BitConverter]::ToInt16($bytes, $offset + 2) -ne 10000) {
            continue
        }

        $matchesRing3Tone = $true
        for ($frame = 1; $frame -lt $toneFrames; $frame++) {
            $expectedSample = if (($frame % 96) -lt 48) { 10000 } else { -10000 }
            $sampleOffset = $offset + $frame * 4
            if ([System.BitConverter]::ToInt16($bytes, $sampleOffset) -ne $expectedSample -or
                [System.BitConverter]::ToInt16($bytes, $sampleOffset + 2) -ne $expectedSample) {
                $matchesRing3Tone = $false
                break
            }
        }
        if ($matchesRing3Tone) {
            $ring3ToneFound = $true
            break
        }
    }
    if (-not $ring3ToneFound) {
        throw "QEMU WAV capture does not contain the Ring 3 audio test signal: $Path"
    }

    Write-Output "QEMU WAV capture passed: Ring 3 PCM, 48000 Hz, stereo, 16-bit, $dataLength PCM bytes"
}

function Stop-QemuSession {
    param($Session)

    if ($null -eq $Session) {
        return
    }
    $shutdownError = $null
    if (-not $Session.Process.HasExited) {
        try {
            $bytes = [System.Text.Encoding]::ASCII.GetBytes("quit`n")
            $Session.MonitorStream.Write($bytes, 0, $bytes.Length)
            if (-not $Session.Process.WaitForExit(5000)) {
                throw 'QEMU did not exit after the monitor quit command'
            }
        } catch {
            $shutdownError = $_
            if (-not $Session.Process.HasExited) {
                Stop-Process -Id $Session.Process.Id
                $Session.Process.WaitForExit()
            }
        }
    }
    $Session.SerialClient.Dispose()
    $Session.MonitorClient.Dispose()

    $captureError = $null
    if ($null -ne $Session.AudioCapturePath -and $null -eq $shutdownError) {
        try {
            Test-QemuWavCapture -Path $Session.AudioCapturePath
        } catch {
            $captureError = $_
        }
    }
    $filesToRemove = $Session.Files
    if ($null -ne $captureError) {
        $filesToRemove = @($Session.Files | Where-Object { $_ -ne $Session.AudioCapturePath })
        Write-Warning "Retaining the failed QEMU audio capture for inspection: $($Session.AudioCapturePath)"
    }
    if ($filesToRemove.Count -gt 0) {
        Remove-Item -LiteralPath $filesToRemove -ErrorAction SilentlyContinue
    }
    if ($null -ne $shutdownError) {
        throw $shutdownError
    }
    if ($null -ne $captureError) {
        throw $captureError
    }
}

function New-TestUdpFrame {
    $payload = [System.Text.Encoding]::ASCII.GetBytes('hello-udp')
    $ipLength = 20 + 8 + $payload.Length
    $frame = New-Object byte[] ([Math]::Max(60, 14 + $ipLength))
    for ($index = 0; $index -lt 6; $index++) {
        $frame[$index] = 0xFF
    }
    [Array]::Copy([byte[]](2, 0, 0, 0, 0, 2), 0, $frame, 6, 6)
    $frame[12] = 0x08
    $frame[13] = 0x00
    $frame[14] = 0x45
    $frame[16] = ($ipLength -shr 8) -band 0xFF
    $frame[17] = $ipLength -band 0xFF
    $frame[18] = 0
    $frame[19] = 1
    $frame[20] = 0x40
    $frame[21] = 0
    $frame[22] = 64
    $frame[23] = 17
    [Array]::Copy([byte[]](10, 0, 2, 3), 0, $frame, 26, 4)
    [Array]::Copy([byte[]](10, 0, 2, 16), 0, $frame, 30, 4)

    [uint32]$sum = 0
    for ($index = 14; $index -lt 34; $index += 2) {
        $sum += ([uint32]$frame[$index] -shl 8) -bor [uint32]$frame[$index + 1]
    }
    while (($sum -shr 16) -ne 0) {
        $sum = ($sum -band 0xFFFF) + ($sum -shr 16)
    }
    [uint16]$ipChecksum = (0xFFFF - [int]$sum) -band 0xFFFF
    $frame[24] = ($ipChecksum -shr 8) -band 0xFF
    $frame[25] = $ipChecksum -band 0xFF

    $udpOffset = 34
    $frame[$udpOffset] = 0x15
    $frame[$udpOffset + 1] = 0xB3
    $frame[$udpOffset + 2] = 0x10
    $frame[$udpOffset + 3] = 0x92
    $udpLength = 8 + $payload.Length
    $frame[$udpOffset + 4] = ($udpLength -shr 8) -band 0xFF
    $frame[$udpOffset + 5] = $udpLength -band 0xFF
    [Array]::Copy($payload, 0, $frame, 42, $payload.Length)
    return ,$frame
}

function Test-QemuVirtioNet {
    $session = $null
    $echoJob = $null
    try {
        & (Join-Path $root 'build.ps1') -KernelFeatures @('qemu-virtio-net-test')
        if ($LASTEXITCODE -ne 0) {
            throw "VirtIO network test build failed with exit code $LASTEXITCODE"
        }

        $echoPort = Get-Random -Minimum 30000 -Maximum 45000
        $qemuPort = Get-Random -Minimum 45001 -Maximum 60000
        $echoJob = Start-Job -ArgumentList $echoPort -ScriptBlock {
            param([int]$Port)
            $udpClient = [System.Net.Sockets.UdpClient]::new($Port)
            $udpClient.Client.ReceiveTimeout = 500
            function Get-InternetChecksum([byte[]]$Bytes) {
                [uint32]$sum = 0
                for ($index = 0; $index -lt $Bytes.Length; $index += 2) {
                    [uint16]$word = [uint16]$Bytes[$index] -shl 8
                    if ($index + 1 -lt $Bytes.Length) {
                        $word = $word -bor [uint16]$Bytes[$index + 1]
                    }
                    $sum += [uint32]$word
                }
                while (($sum -shr 16) -ne 0) {
                    $sum = ($sum -band 0xFFFF) + ($sum -shr 16)
                }
                return [uint16](0xFFFF - $sum)
            }
            function Get-DhcpMessageType([byte[]]$Frame) {
                $offset = 282
                while ($offset -lt $Frame.Length) {
                    $option = [int]$Frame[$offset]
                    $offset++
                    if ($option -eq 0) {
                        continue
                    }
                    if ($option -eq 255 -or $offset -ge $Frame.Length) {
                        return 0
                    }
                    $length = [int]$Frame[$offset]
                    $offset++
                    if ($option -eq 53 -and $length -eq 1 -and $offset -lt $Frame.Length) {
                        return [int]$Frame[$offset]
                    }
                    $offset += $length
                }
                return 0
            }
            function Send-DhcpReply([byte[]]$RequestFrame, $Endpoint, [int]$MessageType) {
                $clientMac = New-Object byte[] 6
                [Array]::Copy($RequestFrame, 6, $clientMac, 0, 6)
                $dhcp = New-Object byte[] 262
                $dhcp[0] = 2
                $dhcp[1] = 1
                $dhcp[2] = 6
                [Array]::Copy($RequestFrame, 46, $dhcp, 4, 4)
                [Array]::Copy([byte[]](0x0A, 0, 2, 77), 0, $dhcp, 16, 4)
                [Array]::Copy($RequestFrame, 52, $dhcp, 10, 2)
                [Array]::Copy($clientMac, 0, $dhcp, 28, 6)
                [Array]::Copy([byte[]](99, 130, 83, 99), 0, $dhcp, 236, 4)
                $dhcp[240] = 53
                $dhcp[241] = 1
                $dhcp[242] = [byte]$MessageType
                $dhcp[243] = 1
                $dhcp[244] = 4
                [Array]::Copy([byte[]](255, 255, 255, 0), 0, $dhcp, 245, 4)
                $dhcp[249] = 3
                $dhcp[250] = 4
                [Array]::Copy([byte[]](10, 0, 2, 2), 0, $dhcp, 251, 4)
                $dhcp[255] = 54
                $dhcp[256] = 4
                [Array]::Copy([byte[]](10, 0, 2, 2), 0, $dhcp, 257, 4)
                $dhcp[261] = 255

                $ipLength = 20 + 8 + $dhcp.Length
                $frame = New-Object byte[] (14 + $ipLength)
                [Array]::Copy($clientMac, 0, $frame, 0, 6)
                [Array]::Copy([byte[]](2, 0, 0, 0, 0, 2), 0, $frame, 6, 6)
                $frame[12] = 0x08
                $frame[13] = 0x00
                $frame[14] = 0x45
                $frame[16] = ($ipLength -shr 8) -band 0xFF
                $frame[17] = $ipLength -band 0xFF
                $frame[18] = 0
                $frame[19] = 1
                $frame[20] = 0x40
                $frame[21] = 0
                $frame[22] = 64
                $frame[23] = 17
                [Array]::Copy([byte[]](10, 0, 2, 2), 0, $frame, 26, 4)
                [Array]::Copy([byte[]](255, 255, 255, 255), 0, $frame, 30, 4)
                $ipHeader = New-Object byte[] 20
                [Array]::Copy($frame, 14, $ipHeader, 0, 20)
                $ipChecksum = Get-InternetChecksum $ipHeader
                $frame[24] = ($ipChecksum -shr 8) -band 0xFF
                $frame[25] = $ipChecksum -band 0xFF
                $udpOffset = 34
                $frame[$udpOffset] = 0
                $frame[$udpOffset + 1] = 67
                $frame[$udpOffset + 2] = 0
                $frame[$udpOffset + 3] = 68
                $udpLength = 8 + $dhcp.Length
                $frame[$udpOffset + 4] = ($udpLength -shr 8) -band 0xFF
                $frame[$udpOffset + 5] = $udpLength -band 0xFF
                [Array]::Copy($dhcp, 0, $frame, 42, $dhcp.Length)
                [void]$udpClient.Send($frame, $frame.Length, $Endpoint)
            }
            function Send-UdpReply(
                [byte[]]$RequestFrame,
                $Endpoint,
                [System.Net.Sockets.UdpClient]$Client,
                [byte[]]$Payload
            ) {
                $ipLength = 20 + 8 + $Payload.Length
                $frameLength = 14 + $ipLength
                $frame = New-Object byte[] ([Math]::Max(60, $frameLength))
                [Array]::Copy($RequestFrame, 6, $frame, 0, 6)
                [Array]::Copy([byte[]](2, 0, 0, 0, 0, 2), 0, $frame, 6, 6)
                $frame[12] = 0x08
                $frame[13] = 0x00
                $frame[14] = 0x45
                $frame[16] = ($ipLength -shr 8) -band 0xFF
                $frame[17] = $ipLength -band 0xFF
                $frame[19] = 1
                $frame[20] = 0x40
                $frame[22] = 64
                $frame[23] = 17
                [Array]::Copy($RequestFrame, 30, $frame, 26, 4)
                [Array]::Copy($RequestFrame, 26, $frame, 30, 4)
                $ipHeader = New-Object byte[] 20
                [Array]::Copy($frame, 14, $ipHeader, 0, 20)
                $ipChecksum = Get-InternetChecksum $ipHeader
                $frame[24] = ($ipChecksum -shr 8) -band 0xFF
                $frame[25] = $ipChecksum -band 0xFF
                $udpOffset = 34
                [Array]::Copy($RequestFrame, 36, $frame, $udpOffset, 2)
                [Array]::Copy($RequestFrame, 34, $frame, $udpOffset + 2, 2)
                $udpLength = 8 + $Payload.Length
                $frame[$udpOffset + 4] = ($udpLength -shr 8) -band 0xFF
                $frame[$udpOffset + 5] = $udpLength -band 0xFF
                [Array]::Copy($Payload, 0, $frame, 42, $Payload.Length)
                [void]$Client.Send($frame, $frame.Length, $Endpoint)
            }
            function Send-TcpReply(
                [byte[]]$RequestFrame,
                $Endpoint,
                [System.Net.Sockets.UdpClient]$Client,
                [uint32]$Sequence,
                [uint32]$Acknowledgement,
                [byte]$Flags,
                [byte[]]$Payload
            ) {
                $tcpLength = 20 + $Payload.Length
                $ipLength = 20 + $tcpLength
                $frame = New-Object byte[] ([Math]::Max(60, 14 + $ipLength))
                [Array]::Copy($RequestFrame, 6, $frame, 0, 6)
                [Array]::Copy([byte[]](2, 0, 0, 0, 0, 2), 0, $frame, 6, 6)
                $frame[12] = 0x08
                $frame[13] = 0x00
                $frame[14] = 0x45
                $frame[16] = ($ipLength -shr 8) -band 0xFF
                $frame[17] = $ipLength -band 0xFF
                $frame[19] = 1
                $frame[20] = 0x40
                $frame[22] = 64
                $frame[23] = 6
                [Array]::Copy($RequestFrame, 30, $frame, 26, 4)
                [Array]::Copy($RequestFrame, 26, $frame, 30, 4)
                $ipHeader = New-Object byte[] 20
                [Array]::Copy($frame, 14, $ipHeader, 0, 20)
                $ipChecksum = Get-InternetChecksum $ipHeader
                $frame[24] = ($ipChecksum -shr 8) -band 0xFF
                $frame[25] = $ipChecksum -band 0xFF
                $tcpOffset = 34
                [Array]::Copy($RequestFrame, 36, $frame, $tcpOffset, 2)
                [Array]::Copy($RequestFrame, 34, $frame, $tcpOffset + 2, 2)
                $frame[$tcpOffset + 4] = ($Sequence -shr 24) -band 0xFF
                $frame[$tcpOffset + 5] = ($Sequence -shr 16) -band 0xFF
                $frame[$tcpOffset + 6] = ($Sequence -shr 8) -band 0xFF
                $frame[$tcpOffset + 7] = $Sequence -band 0xFF
                $frame[$tcpOffset + 8] = ($Acknowledgement -shr 24) -band 0xFF
                $frame[$tcpOffset + 9] = ($Acknowledgement -shr 16) -band 0xFF
                $frame[$tcpOffset + 10] = ($Acknowledgement -shr 8) -band 0xFF
                $frame[$tcpOffset + 11] = $Acknowledgement -band 0xFF
                $frame[$tcpOffset + 12] = 0x50
                $frame[$tcpOffset + 13] = $Flags
                $frame[$tcpOffset + 14] = 0x10
                $frame[$tcpOffset + 15] = 0
                [Array]::Copy($Payload, 0, $frame, $tcpOffset + 20, $Payload.Length)
                $tcpBytes = New-Object byte[] $tcpLength
                [Array]::Copy($frame, $tcpOffset, $tcpBytes, 0, $tcpLength)
                $pseudo = New-Object byte[] (12 + $tcpLength)
                [Array]::Copy($frame, 26, $pseudo, 0, 8)
                $pseudo[9] = 6
                $pseudo[10] = ($tcpLength -shr 8) -band 0xFF
                $pseudo[11] = $tcpLength -band 0xFF
                [Array]::Copy($tcpBytes, 0, $pseudo, 12, $tcpLength)
                $tcpChecksum = Get-InternetChecksum $pseudo
                $frame[$tcpOffset + 16] = ($tcpChecksum -shr 8) -band 0xFF
                $frame[$tcpOffset + 17] = $tcpChecksum -band 0xFF
                [void]$Client.Send($frame, $frame.Length, $Endpoint)
            }
            try {
                while ($true) {
                    $endpoint = [System.Net.IPEndPoint]::new([System.Net.IPAddress]::Any, 0)
                    try {
                        $bytes = $udpClient.Receive([ref]$endpoint)
                    } catch [System.Net.Sockets.SocketException] {
                        if ($_.Exception.SocketErrorCode -eq [System.Net.Sockets.SocketError]::TimedOut) {
                            continue
                        }
                        throw
                    }
                    if ($bytes.Length -ge 42 `
                            -and $bytes[12] -eq 0x08 -and $bytes[13] -eq 0x06 `
                            -and $bytes[20] -eq 0 -and $bytes[21] -eq 2) {
                        [void]$udpClient.Send($bytes, $bytes.Length, $endpoint)
                        Write-Output 'Observed guest ARP reply'
                        continue
                    }
                    if ($bytes.Length -ge 42 `
                            -and $bytes[12] -eq 0x08 -and $bytes[13] -eq 0x06 `
                            -and $bytes[14] -eq 0 -and $bytes[15] -eq 1 `
                            -and $bytes[16] -eq 0x08 -and $bytes[17] -eq 0 `
                            -and $bytes[18] -eq 6 -and $bytes[19] -eq 4 `
                            -and $bytes[20] -eq 0 -and $bytes[21] -eq 1) {
                        $reply = New-Object byte[] 60
                        $peerMac = [byte[]](2, 0, 0, 0, 0, 2)
                        [Array]::Copy($bytes, 6, $reply, 0, 6)
                        [Array]::Copy($peerMac, 0, $reply, 6, 6)
                        $reply[12] = 0x08
                        $reply[13] = 0x06
                        $reply[15] = 1
                        $reply[16] = 0x08
                        $reply[18] = 6
                        $reply[19] = 4
                        $reply[21] = 2
                        [Array]::Copy($peerMac, 0, $reply, 22, 6)
                        [Array]::Copy($bytes, 38, $reply, 28, 4)
                        [Array]::Copy($bytes, 22, $reply, 32, 6)
                        [Array]::Copy($bytes, 28, $reply, 38, 4)
                        [void]$udpClient.Send($reply, $reply.Length, $endpoint)
                        Write-Output 'Replied to ARP request'
                        continue
                    }
                    if ($bytes.Length -ge 54 `
                            -and $bytes[12] -eq 0x08 -and $bytes[13] -eq 0x00 `
                            -and $bytes[23] -eq 6 `
                            -and $bytes[36] -eq 0 -and $bytes[37] -eq 80 `
                            -and (([int]$bytes[47] -band 0x02) -ne 0)) {
                        $guestSequence = ([uint32]$bytes[38] -shl 24) `
                            -bor ([uint32]$bytes[39] -shl 16) `
                            -bor ([uint32]$bytes[40] -shl 8) `
                            -bor [uint32]$bytes[41]
                        Send-TcpReply $bytes $endpoint $udpClient 0x20000001 ([uint32]($guestSequence + 1)) 0x12 ([byte[]]@())
                        Write-Output 'Observed guest TCP SYN and replied SYNACK'
                        continue
                    }
                    if ($bytes.Length -eq 60 `
                            -and $bytes[12] -eq 0x08 -and $bytes[13] -eq 0x00 `
                            -and $bytes[23] -eq 6 `
                            -and $bytes[36] -eq 0 -and $bytes[37] -eq 80 `
                            -and $bytes[47] -eq 0x10) {
                        continue
                    }
                    if ($bytes.Length -ge 74 `
                            -and $bytes[12] -eq 0x08 -and $bytes[13] -eq 0x00 `
                            -and $bytes[23] -eq 6 `
                            -and $bytes[36] -eq 0 -and $bytes[37] -eq 80 `
                            -and $bytes[54] -eq 0x47 -and $bytes[55] -eq 0x45 `
                            -and $bytes[56] -eq 0x54 -and $bytes[57] -eq 0x20 `
                            -and $bytes[58] -eq 0x2F) {
                        $ipLength = ([int]$bytes[16] -shl 8) -bor [int]$bytes[17]
                        $payloadLength = $ipLength - 40
                        $guestSequence = ([uint32]$bytes[38] -shl 24) `
                            -bor ([uint32]$bytes[39] -shl 16) `
                            -bor ([uint32]$bytes[40] -shl 8) `
                            -bor [uint32]$bytes[41]
                        $response = [byte[]][System.Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Length: 2`r`nConnection: close`r`n`r`nOK")
                        Send-TcpReply $bytes $endpoint $udpClient 0x20000004 ([uint32]($guestSequence + $payloadLength)) 0x18 $response
                        Write-Output 'Observed guest HTTP GET and replied 200 OK'
                        continue
                    }
                    if ($bytes.Length -ge 54 `
                            -and $bytes[12] -eq 0x08 -and $bytes[13] -eq 0x00 `
                            -and $bytes[23] -eq 6 `
                            -and $bytes[36] -eq 0 -and $bytes[37] -eq 80 `
                            -and $bytes[54] -eq 0x74 -and $bytes[55] -eq 0x63 `
                            -and $bytes[56] -eq 0x70 -and $bytes[57] -eq 0x2D `
                            -and $bytes[58] -eq 0x70 -and $bytes[59] -eq 0x69 `
                            -and $bytes[60] -eq 0x6E -and $bytes[61] -eq 0x67) {
                        $guestSequence = ([uint32]$bytes[38] -shl 24) `
                            -bor ([uint32]$bytes[39] -shl 16) `
                            -bor ([uint32]$bytes[40] -shl 8) `
                            -bor [uint32]$bytes[41]
                        Send-TcpReply $bytes $endpoint $udpClient 0x20000002 ([uint32]($guestSequence + 8)) 0x18 ([byte[]][System.Text.Encoding]::ASCII.GetBytes('tcp-pong'))
                        Write-Output 'Observed guest TCP payload and replied tcp-pong'
                        continue
                    }
                    if ($bytes.Length -ge 54 `
                            -and $bytes[12] -eq 0x08 -and $bytes[13] -eq 0x00 `
                            -and $bytes[23] -eq 6 `
                            -and $bytes[36] -eq 0 -and $bytes[37] -eq 80 `
                            -and (([int]$bytes[47] -band 0x01) -ne 0)) {
                        $guestSequence = ([uint32]$bytes[38] -shl 24) `
                            -bor ([uint32]$bytes[39] -shl 16) `
                            -bor ([uint32]$bytes[40] -shl 8) `
                            -bor [uint32]$bytes[41]
                        Send-TcpReply $bytes $endpoint $udpClient 0x20000003 ([uint32]($guestSequence + 1)) 0x11 ([byte[]]@())
                        Write-Output 'Observed guest TCP FIN'
                        continue
                    }
                    if ($bytes.Length -ge 50 `
                            -and $bytes[12] -eq 0x08 -and $bytes[13] -eq 0x00 `
                            -and $bytes[23] -eq 17 `
                            -and $bytes[26] -eq 10 -and $bytes[27] -eq 0 `
                            -and $bytes[28] -eq 2 -and $bytes[29] -eq 16 `
                            -and $bytes[30] -eq 10 -and $bytes[31] -eq 0 `
                            -and $bytes[32] -eq 2 -and $bytes[33] -eq 4 `
                            -and $bytes[34] -eq 0x10 -and $bytes[35] -eq 0x93 `
                            -and $bytes[36] -eq 0x13 -and $bytes[37] -eq 0x89 `
                            -and $bytes[42] -eq 0x6F -and $bytes[43] -eq 0x75 `
                            -and $bytes[44] -eq 0x74 -and $bytes[45] -eq 0x62 `
                            -and $bytes[46] -eq 0x6F -and $bytes[47] -eq 0x75 `
                            -and $bytes[48] -eq 0x6E -and $bytes[49] -eq 0x64) {
                        Write-Output 'Observed guest UDP datagram'
                        continue
                    }
                    if ($bytes.Length -ge 72 `
                            -and $bytes[12] -eq 0x08 -and $bytes[13] -eq 0x00 `
                            -and $bytes[23] -eq 17 `
                            -and $bytes[26] -eq 10 -and $bytes[27] -eq 0 `
                            -and $bytes[28] -eq 2 -and $bytes[29] -eq 16 `
                            -and $bytes[30] -eq 10 -and $bytes[31] -eq 0 `
                            -and $bytes[32] -eq 2 -and $bytes[33] -eq 3 `
                            -and $bytes[36] -eq 0 -and $bytes[37] -eq 53 `
                            -and $bytes[54] -eq 7 -and $bytes[55] -eq 0x65 `
                            -and $bytes[56] -eq 0x78 -and $bytes[57] -eq 0x61 `
                            -and $bytes[58] -eq 0x6D -and $bytes[59] -eq 0x70 `
                            -and $bytes[60] -eq 0x6C -and $bytes[61] -eq 0x65 `
                            -and $bytes[62] -eq 4 -and $bytes[63] -eq 0x74 `
                            -and $bytes[64] -eq 0x65 -and $bytes[65] -eq 0x73 `
                            -and $bytes[66] -eq 0x74) {
                        $response = New-Object byte[] 46
                        $response[0] = $bytes[42]
                        $response[1] = $bytes[43]
                        $response[2] = 0x81
                        $response[3] = 0x80
                        $response[4] = 0
                        $response[5] = 1
                        $response[6] = 0
                        $response[7] = 1
                        [Array]::Copy($bytes, 54, $response, 12, 14)
                        $response[26] = 0
                        $response[27] = 1
                        $response[28] = 0
                        $response[29] = 1
                        $response[30] = 0xC0
                        $response[31] = 0x0C
                        $response[32] = 0
                        $response[33] = 1
                        $response[34] = 0
                        $response[35] = 1
                        $response[36] = 0
                        $response[37] = 0
                        $response[38] = 0
                        $response[39] = 60
                        $response[40] = 0
                        $response[41] = 4
                        $response[42] = 192
                        $response[43] = 0
                        $response[44] = 2
                        $response[45] = 123
                        Send-UdpReply $bytes $endpoint $udpClient $response
                        Write-Output 'Replied to DNS A-record query'
                        continue
                    }
                    if ($bytes.Length -ge 53 `
                            -and $bytes[12] -eq 0x08 -and $bytes[13] -eq 0x00 `
                            -and $bytes[23] -eq 17 `
                            -and $bytes[26] -eq 10 -and $bytes[27] -eq 0 `
                            -and $bytes[28] -eq 2 -and $bytes[29] -eq 16 `
                            -and $bytes[30] -eq 10 -and $bytes[31] -eq 0 `
                            -and $bytes[32] -eq 2 -and $bytes[33] -eq 5 `
                            -and $bytes[34] -eq 0x10 -and $bytes[35] -eq 0x94 `
                            -and $bytes[36] -eq 0x13 -and $bytes[37] -eq 0x8A `
                            -and $bytes[42] -eq 0x73 -and $bytes[43] -eq 0x6F `
                            -and $bytes[44] -eq 0x63 -and $bytes[45] -eq 0x6B `
                            -and $bytes[46] -eq 0x65 -and $bytes[47] -eq 0x74 `
                            -and $bytes[48] -eq 0x2D -and $bytes[49] -eq 0x70 `
                            -and $bytes[50] -eq 0x69 -and $bytes[51] -eq 0x6E `
                            -and $bytes[52] -eq 0x67) {
                        Send-UdpReply $bytes $endpoint $udpClient ([byte[]][System.Text.Encoding]::ASCII.GetBytes('long-reply'))
                        Send-UdpReply $bytes $endpoint $udpClient ([byte[]][System.Text.Encoding]::ASCII.GetBytes('socket-pong'))
                        Write-Output 'Replied to user-space UDP socket'
                        continue
                    }
                    if ($bytes.Length -ge 260 `
                            -and $bytes[12] -eq 0x08 -and $bytes[13] -eq 0x00 `
                            -and $bytes[23] -eq 17 `
                            -and $bytes[36] -eq 0 -and $bytes[37] -eq 67) {
                        $dhcpType = Get-DhcpMessageType $bytes
                        if ($dhcpType -eq 1) {
                            Send-DhcpReply $bytes $endpoint 2
                            Write-Output 'Issued DHCP offer'
                            continue
                        }
                        if ($dhcpType -eq 3) {
                            Send-DhcpReply $bytes $endpoint 5
                            Write-Output 'Issued DHCP acknowledgement'
                            continue
                        }
                    }
                    [void]$udpClient.Send($bytes, $bytes.Length, $endpoint)
                    Write-Output "Echoed Ethernet datagram: $($bytes.Length) bytes"
                }
            } finally {
                $udpClient.Dispose()
            }
        }
        Start-Sleep -Milliseconds 250
        if ($echoJob.State -ne 'Running') {
            $echoOutput = Receive-Job -Job $echoJob
            throw "Could not start the UDP frame echo peer: $echoOutput"
        }

        $session = Start-QemuSession `
            -DisableVideo $true `
            -Cpu 'max,+x2apic' `
            -CpuCount 1 `
            -NetworkBackend "socket,id=net0,udp=127.0.0.1:$echoPort,localaddr=127.0.0.1:$qemuPort"
        Wait-QemuText -Session $session -Text 'Secure RNG: RDRAND 32-byte probe passed'
        Wait-QemuText -Session $session -Text 'RX/TX queues ready'
        Wait-QemuText -Session $session -Text 'VirtIO net: starting frame loopback'
        Wait-QemuText -Session $session -Text 'VirtIO net: ARP request transmitted'
        Wait-QemuText -Session $session -Text 'VirtIO net: test peer resolved by ARP'
        Wait-QemuText -Session $session -Text 'VirtIO net: test frame transmitted'
        Wait-QemuText -Session $session -Text 'VirtIO net: test frame echoed'
        Wait-QemuText -Session $session -Text 'VirtIO net: frame loopback passed'
        Wait-QemuText -Session $session -Text 'os> '
        $networkOutputStart = $session.Output.Length
        Send-QemuSerial -Session $session -Text "net`r"
        Wait-QemuText -Session $session -Text 'Network: VirtIO-net background service active' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text '10.0.2.15/24  gateway: 10.0.2.2' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text 'os> ' -StartIndex $networkOutputStart

        $arpProbe = New-Object byte[] 60
        for ($index = 0; $index -lt 6; $index++) {
            $arpProbe[$index] = 0xFF
        }
        $peerMac = [byte[]](2, 0, 0, 0, 0, 2)
        [Array]::Copy($peerMac, 0, $arpProbe, 6, 6)
        $arpProbe[12] = 0x08
        $arpProbe[13] = 0x06
        $arpProbe[15] = 1
        $arpProbe[16] = 0x08
        $arpProbe[18] = 6
        $arpProbe[19] = 4
        $arpProbe[21] = 1
        [Array]::Copy($peerMac, 0, $arpProbe, 22, 6)
        [Array]::Copy([byte[]](10, 0, 2, 2), 0, $arpProbe, 28, 4)
        [Array]::Copy([byte[]](10, 0, 2, 15), 0, $arpProbe, 38, 4)
        $probeClient = [System.Net.Sockets.UdpClient]::new()
        try {
            $qemuEndpoint = [System.Net.IPEndPoint]::new([System.Net.IPAddress]::Loopback, $qemuPort)
            [void]$probeClient.Send($arpProbe, $arpProbe.Length, $qemuEndpoint)
        } finally {
            $probeClient.Dispose()
        }
        $arpReplyDeadline = (Get-Date).AddSeconds(5)
        $guestArpReplyObserved = $false
        while ((Get-Date) -lt $arpReplyDeadline) {
            $peerOutput = (Receive-Job -Job $echoJob -Keep | Out-String)
            if ($peerOutput.Contains('Observed guest ARP reply')) {
                $guestArpReplyObserved = $true
                break
            }
            if ($echoJob.State -ne 'Running') {
                throw "ARP peer stopped before the guest replied: $peerOutput"
            }
            Start-Sleep -Milliseconds 50
        }
        if (-not $guestArpReplyObserved) {
            throw 'The guest did not answer the injected ARP request'
        }
        $networkOutputStart = $session.Output.Length
        Send-QemuSerial -Session $session -Text "net`r"
        Wait-QemuText -Session $session -Text 'ARP entries: 1' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text 'os> ' -StartIndex $networkOutputStart
        $networkOutputStart = $session.Output.Length
        Send-QemuSerial -Session $session -Text "net config 10.0.2.16/24 10.0.2.2`r"
        Wait-QemuText -Session $session -Text 'Network: static IPv4 updated to 10.0.2.16/24' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text 'os> ' -StartIndex $networkOutputStart
        $networkOutputStart = $session.Output.Length
        Send-QemuSerial -Session $session -Text "net resolve 10.0.2.3`r"
        Wait-QemuText -Session $session -Text 'Network: resolved 10.0.2.3 at 02:00:00:00:00:02' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text 'os> ' -StartIndex $networkOutputStart
        $networkOutputStart = $session.Output.Length
        Send-QemuSerial -Session $session -Text "net`r"
        Wait-QemuText -Session $session -Text '10.0.2.16/24  gateway: 10.0.2.2' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text 'ARP entries: 1' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text 'os> ' -StartIndex $networkOutputStart
        $networkOutputStart = $session.Output.Length
        Send-QemuSerial -Session $session -Text "net udp listen 4242`r"
        Wait-QemuText -Session $session -Text 'Network: UDP endpoint listening on 4242' -StartIndex $networkOutputStart
        $udpProbe = New-TestUdpFrame
        $probeClient = [System.Net.Sockets.UdpClient]::new()
        try {
            $qemuEndpoint = [System.Net.IPEndPoint]::new([System.Net.IPAddress]::Loopback, $qemuPort)
            [void]$probeClient.Send($udpProbe, $udpProbe.Length, $qemuEndpoint)
        } finally {
            $probeClient.Dispose()
        }
        Wait-QemuText -Session $session -Text 'Network: UDP received from 10.0.2.3:5555 payload=68656C6C6F2D756470' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text 'os> ' -StartIndex $networkOutputStart
        $networkOutputStart = $session.Output.Length
        Send-QemuSerial -Session $session -Text "net udp send 4243 10.0.2.4 5001 outbound`r"
        Wait-QemuText -Session $session -Text 'Network: UDP datagram sent to 10.0.2.4:5001' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text 'os> ' -StartIndex $networkOutputStart
        $outgoingUdpDeadline = (Get-Date).AddSeconds(5)
        $guestUdpObserved = $false
        while ((Get-Date) -lt $outgoingUdpDeadline) {
            $peerOutput = (Receive-Job -Job $echoJob -Keep | Out-String)
            if ($peerOutput.Contains('Observed guest UDP datagram')) {
                $guestUdpObserved = $true
                break
            }
            if ($echoJob.State -ne 'Running') {
                throw "UDP peer stopped before observing the guest datagram: $peerOutput"
            }
            Start-Sleep -Milliseconds 50
        }
        if (-not $guestUdpObserved) {
            throw 'The UDP peer did not observe the guest datagram'
        }
        for ($socketRun = 0; $socketRun -lt 2; $socketRun++) {
            $socketOutputStart = $session.Output.Length
            Send-QemuSerial -Session $session -Text "run bin/hello-net.elf`r"
            Wait-QemuText -Session $session -Text 'Ring 3: DNS ABI v1 A-record resolution passed' -StartIndex $socketOutputStart
            Wait-QemuText -Session $session -Text 'Ring 3: TLS ABI v1 profile/open/close passed' -StartIndex $socketOutputStart
            Wait-QemuText -Session $session -Text 'Ring 3: minimal TCP handshake/data/close passed' -StartIndex $socketOutputStart
            Wait-QemuText -Session $session -Text 'Ring 3: UDP socket ABI v1 send/receive passed' -StartIndex $socketOutputStart
            Wait-QemuText -Session $session -Text 'Process: user task exited with status 0; address space reclaimed' -StartIndex $socketOutputStart
            Wait-QemuText -Session $session -Text 'os> ' -StartIndex $socketOutputStart
        }
        $peerOutput = (Receive-Job -Job $echoJob -Keep | Out-String)
        if ([regex]::Matches($peerOutput, 'Replied to user-space UDP socket').Count -lt 2) {
            throw "The UDP peer did not answer both Ring 3 socket tests: $peerOutput"
        }
        if ([regex]::Matches($peerOutput, 'Replied to DNS A-record query').Count -lt 2) {
            throw "The UDP peer did not answer both Ring 3 DNS tests: $peerOutput"
        }
        if ([regex]::Matches($peerOutput, 'Observed guest TCP SYN and replied SYNACK').Count -lt 2) {
            throw "The peer did not complete both Ring 3 TCP handshakes: $peerOutput"
        }
        if ([regex]::Matches($peerOutput, 'Observed guest TCP payload and replied tcp-pong').Count -lt 2) {
            throw "The peer did not echo both Ring 3 TCP payload tests: $peerOutput"
        }
        $networkOutputStart = $session.Output.Length
        Send-QemuSerial -Session $session -Text "net http 10.0.2.5 /`r"
        Wait-QemuText -Session $session -Text 'Network: HTTP status 200 body=OK' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text 'os> ' -StartIndex $networkOutputStart
        $peerOutput = (Receive-Job -Job $echoJob -Keep | Out-String)
        if (-not $peerOutput.Contains('Observed guest HTTP GET and replied 200 OK')) {
            throw "The peer did not answer the shell HTTP GET: $peerOutput"
        }
        $networkOutputStart = $session.Output.Length
        Send-QemuSerial -Session $session -Text "net dhcp`r"
        Wait-QemuText -Session $session -Text 'Network: DHCP discover sent' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text 'Network: DHCP configured 10.0.2.77/24 gateway 10.0.2.2' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text 'os> ' -StartIndex $networkOutputStart
        $networkOutputStart = $session.Output.Length
        Send-QemuSerial -Session $session -Text "net`r"
        Wait-QemuText -Session $session -Text '10.0.2.77/24  gateway: 10.0.2.2' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text 'ARP entries: 0' -StartIndex $networkOutputStart
        Wait-QemuText -Session $session -Text 'os> ' -StartIndex $networkOutputStart
        Write-Output 'QEMU VirtIO network configuration, ARP, UDP send/receive, DHCP, and IPv4 tests passed.'
    } finally {
        try {
            Stop-QemuSession -Session $session
        } finally {
            if ($null -ne $echoJob) {
                if ($echoJob.State -eq 'Running') {
                    Stop-Job -Job $echoJob
                }
                Receive-Job -Job $echoJob
                Remove-Job -Job $echoJob -Force
            }
            & (Join-Path $root 'build.ps1')
            if ($LASTEXITCODE -ne 0) {
                throw "Default kernel rebuild after VirtIO network test failed with exit code $LASTEXITCODE"
            }
        }
    }
}

if ($OnlyVirtioNet) {
    Test-QemuVirtioNet
    return
}

if ($OnlyCRuntime) {
    $session = $null
    try {
        $session = Start-QemuSession -DisableVideo $true -Cpu 'max,+x2apic' -CpuCount 1
        Wait-QemuText -Session $session -Text 'Filesystem: unformatted'
        Wait-QemuText -Session $session -Text 'os> '

        Send-QemuSerial -Session $session -Text "format yes`r"
        Wait-QemuText -Session $session -Text 'Filesystem: FAT16 formatted and mounted'
        Wait-QemuText -Session $session -Text 'os> '

        $cRuntimeStart = $session.Output.Length
        Send-QemuSerial -Session $session -Text "run bin/hello-cruntime.elf`r"
        Wait-QemuText -Session $session -Text 'stdio-format:-42/2a' -StartIndex $cRuntimeStart
        Wait-QemuText -Session $session -Text 'stdio-error:ok' -StartIndex $cRuntimeStart
        Wait-QemuText -Session $session -Text 'stdio-put:x' -StartIndex $cRuntimeStart
        Wait-QemuText -Session $session -Text 'Ring 3: C allocation, file, and stdio tests passed' -StartIndex $cRuntimeStart
        Wait-QemuText -Session $session -Text 'Process: user task exited with status 0; address space reclaimed' -StartIndex $cRuntimeStart
        Wait-QemuText -Session $session -Text 'os> ' -StartIndex $cRuntimeStart
        Write-Output 'QEMU C stdio/file/WAD ABI test passed.'
    } finally {
        if ($null -ne $session) {
            Stop-QemuSession -Session $session
        }
    }
    return
}

if (-not $OnlyFilesystem) {
$session = $null
try {
    $session = Start-QemuSession -DisableVideo $false -Cpu 'max,+x2apic' -CpuCount 4 -CaptureAudio
    Wait-QemuText -Session $session -Text 'Heap: physical-frame growth passed'
    Wait-QemuText -Session $session -Text '512 KiB committed'
    Wait-QemuText -Session $session -Text 'NX and supervisor write-protect enabled'
    Wait-QemuText -Session $session -Text 'PCI: bus scan complete; buses='
    Wait-QemuText -Session $session -Text 'Audio: Intel HDA controller reset; output streams='
    Wait-QemuText -Session $session -Text 'codec mask=0x1'
    Wait-QemuText -Session $session -Text 'codec vendor=0x1AF40012'
    Wait-QemuText -Session $session -Text 'output pin=3 dac=2 route nodes=2'
    Wait-QemuText -Session $session -Text 'PCM ring started'
    Wait-QemuText -Session $session -Text 'PCI: USB controller detected'
    Wait-QemuText -Session $session -Text 'PCI: driver match=virtio-blk'
    Wait-QemuText -Session $session -Text 'VirtIO block: capacity='
    Wait-QemuText -Session $session -Text 'VirtIO block: sector 0 read passed'
    Wait-QemuText -Session $session -Text 'kernel RX/R/RW supervisor mappings verified'
    Wait-QemuText -Session $session -Text 'HHDM memory-map range marked non-executable'
    Wait-QemuText -Session $session -Text 'HHDM RAM writable/NX supervisor mapping verified'
    Wait-QemuText -Session $session -Text 'W+X=0 user=0 executable-outside-kernel=0'
    Wait-QemuText -Session $session -Text 'other=0'
    Wait-QemuText -Session $session -Text 'ACPI: MADT found'
    Wait-QemuText -Session $session -Text 'Interrupts: x2APIC/IOAPIC active'
    Wait-QemuText -Session $session -Text '4 CPUs schedulable; 0 excess APs parked'
    Wait-QemuText -Session $session -Text 'GDT/TSS: per-CPU tables loaded on 4 CPUs'
    Wait-QemuText -Session $session -Text 'Ring 3: contained user exception vector 6'
    Wait-QemuText -Session $session -Text 'Ring 3: syscall return and user-fault containment passed'
    Wait-QemuText -Session $session -Text 'ELF: validated 3 PT_LOAD segments with W^X enforced'
    Wait-QemuText -Session $session -Text 'Process: isolated user task installed on BSP'
    Wait-QemuText -Session $session -Text 'active=2'
    Wait-QemuText -Session $session -Text 'SMP: scheduler active on 4 CPUs'
    Wait-QemuTlbShootdowns -Session $session
    Wait-QemuText -Session $session -Text 'ELF program: hello from initramfs'
    Wait-QemuText -Session $session -Text 'ELF program: resumed after sleep'
    Wait-QemuText -Session $session -Text 'ELF program: second application from initramfs'
    Wait-QemuText -Session $session -Text 'ELF program: Ring 3 audio write, handle limit, and cleanup setup passed'
    $initialExitText = 'Process: user task exited with status 0; address space reclaimed'
    Wait-QemuTextCount -Session $session -Text $initialExitText -Count 2
    Wait-QemuText -Session $session -Text '4-KiB paging map/unmap passed'
    Wait-QemuText -Session $session -Text 'CR3 switching and sibling address-space isolation passed'
    Wait-QemuText -Session $session -Text 'active-address-space tracking and teardown guard passed'
    Wait-QemuText -Session $session -Text 'BSP switched to guarded bootstrap stack'
    Wait-QemuText -Session $session -Text 'COM1 receive IRQ enabled'
    Wait-QemuText -Session $session -Text 'PIT at 100 Hz'
    Wait-QemuText -Session $session -Text 'PS/2 mouse initialized'
    Wait-QemuText -Session $session -Text 'os> '

    $diskOutputStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "disk`r"
    Wait-QemuText -Session $session -Text 'Disk: VirtIO block sectors=16384 capacity=8 MiB mode=read-write' -StartIndex $diskOutputStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $diskOutputStart

    $processListStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "ps`r"
    Wait-QemuText -Session $session -Text 'PID STATE' -StartIndex $processListStart
    Wait-QemuText -Session $session -Text '1 exited 0' -StartIndex $processListStart
    Wait-QemuText -Session $session -Text '2 exited 0' -StartIndex $processListStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $processListStart

    $waitStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "wait 1`r"
    Wait-QemuText -Session $session -Text 'Process: pid=1 exited with status 0' -StartIndex $waitStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $waitStart

    $runOutputStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text ('run bin/hello-user.elf first "two words"' + "`r")
    Wait-QemuText -Session $session -Text 'Process: isolated user task installed on CPU 1; pid=3' -StartIndex $runOutputStart
    Wait-QemuText -Session $session -Text 'pid=3' -StartIndex $runOutputStart
    Wait-QemuText -Session $session -Text 'ELF: validated 3 PT_LOAD segments with W^X enforced' -StartIndex $runOutputStart
    Wait-QemuText -Session $session -Text 'ELF program: hello from initramfs' -StartIndex $runOutputStart
    Wait-QemuText -Session $session -Text 'ELF arguments: first | two words' -StartIndex $runOutputStart
    Wait-QemuText -Session $session -Text 'ELF program: resumed after sleep' -StartIndex $runOutputStart
    Wait-QemuText -Session $session -Text 'Process: user task exited with status 0; address space reclaimed' -StartIndex $runOutputStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $runOutputStart

    $waitCompletedStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "wait 3`r"
    Wait-QemuText -Session $session -Text 'Process: pid=3 exited with status 0' -StartIndex $waitCompletedStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $waitCompletedStart

    $secondProgramOutputStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "run bin/hello-second.elf`r"
    Wait-QemuText -Session $session -Text 'pid=4' -StartIndex $secondProgramOutputStart
    Wait-QemuText -Session $session -Text 'ELF: validated 3 PT_LOAD segments with W^X enforced' -StartIndex $secondProgramOutputStart
    Wait-QemuText -Session $session -Text 'ELF program: second application from initramfs' -StartIndex $secondProgramOutputStart
    Wait-QemuText -Session $session -Text 'ELF program: Ring 3 audio write, handle limit, and cleanup setup passed' -StartIndex $secondProgramOutputStart
    Wait-QemuText -Session $session -Text 'Process: user task exited with status 0; address space reclaimed' -StartIndex $secondProgramOutputStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $secondProgramOutputStart

    $pieProgramOutputStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "run bin/hello-pie.elf`r"
    Wait-QemuText -Session $session -Text 'PIE entry ' -StartIndex $pieProgramOutputStart
    Wait-QemuText -Session $session -Text 'ELF program: PIE load and relative relocation passed' -StartIndex $pieProgramOutputStart
    Wait-QemuText -Session $session -Text 'Process: user task exited with status 0; address space reclaimed' -StartIndex $pieProgramOutputStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $pieProgramOutputStart

    $dynamicProgramOutputStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "run bin/hello-dynlink.elf`r"
    Wait-QemuText -Session $session -Text 'pid=6' -StartIndex $dynamicProgramOutputStart
    Wait-QemuText -Session $session -Text 'ELF program: bounded dynamic library relocation passed' -StartIndex $dynamicProgramOutputStart
    Wait-QemuText -Session $session -Text 'Process: user task exited with status 0; address space reclaimed' -StartIndex $dynamicProgramOutputStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $dynamicProgramOutputStart

    $blockingWaitStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "run`rwait 7`r"
    Wait-QemuText -Session $session -Text 'pid=7' -StartIndex $blockingWaitStart
    Wait-QemuText -Session $session -Text 'ELF program: resumed after sleep' -StartIndex $blockingWaitStart
    Wait-QemuText -Session $session -Text 'Process: pid=7 exited with status 0' -StartIndex $blockingWaitStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $blockingWaitStart

    for ($processId = 8; $processId -le 17; $processId++) {
        $processCycleStart = $session.Output.Length
        Send-QemuSerial -Session $session -Text "run`rwait $processId`r"
        Wait-QemuText -Session $session -Text "pid=$processId" -StartIndex $processCycleStart
        Wait-QemuText -Session $session -Text "address space reclaimed (pid=$processId)" -StartIndex $processCycleStart
        Wait-QemuText -Session $session -Text "Process: pid=$processId exited with status 0" -StartIndex $processCycleStart
        Wait-QemuText -Session $session -Text 'os> ' -StartIndex $processCycleStart
    }

    $missingProgramOutputStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "run bin/missing.elf`r"
    Wait-QemuText -Session $session -Text 'Initramfs: requested file is missing' -StartIndex $missingProgramOutputStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $missingProgramOutputStart

    Start-Sleep -Seconds 2
    $uptimeOutputStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "uptime`r"
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $uptimeOutputStart
    if ($session.Output.ToString() -notmatch 'Uptime: [1-9]\d*(\.\d)? seconds') {
        throw 'PIT uptime did not advance in QEMU'
    }

    $taskOutput = Wait-QemuHeapStress -Session $session -ExpectedCpuCount 4
    $taskMatch = [regex]::Match($taskOutput, 'Tasks: worker-1=(\d+) worker-2=(\d+)')
    if (-not $taskMatch.Success -or
        [int64]$taskMatch.Groups[1].Value -le 0 -or
        [int64]$taskMatch.Groups[2].Value -le 1) {
        throw "Preemptive task scheduling or timed wakeup did not work`n$taskOutput"
    }
    $cpuTicksMatch = [regex]::Match($taskOutput, 'CPU ticks: ([^\r\n]+)')
    $cpuTickMatches = [regex]::Matches($cpuTicksMatch.Groups[1].Value, '(\d+)=(\d+)')
    if (-not $cpuTicksMatch.Success -or $cpuTickMatches.Count -lt 4) {
        throw 'Per-CPU scheduler tick output is incomplete'
    }
    for ($cpu = 0; $cpu -lt 4; $cpu++) {
        $cpuTick = [regex]::Match($cpuTicksMatch.Groups[1].Value, "(?:^| )$cpu=(\d+)")
        if (-not $cpuTick.Success -or [int64]$cpuTick.Groups[1].Value -le 0) {
            throw "CPU $cpu did not receive scheduler tick IPIs"
        }
    }
    $cpuTasksMatch = [regex]::Match($taskOutput, 'CPU tasks: ([^\r\n]+)')
    for ($cpu = 0; $cpu -lt 4; $cpu++) {
        $cpuTasks = [regex]::Match($cpuTasksMatch.Groups[1].Value, "(?:^| )$cpu=(\d+)/(\d+)")
        if (-not $cpuTasks.Success -or
            [int64]$cpuTasks.Groups[1].Value -le 0 -or
            [int64]$cpuTasks.Groups[2].Value -le 0) {
            throw "Kernel worker tasks did not run on CPU $cpu"
        }
    }
    $tssUpdates = [regex]::Match($taskOutput, 'TSS stack updates: ([^\r\n]+)')
    for ($cpu = 0; $cpu -lt 4; $cpu++) {
        $cpuUpdates = [regex]::Match($tssUpdates.Groups[1].Value, "(?:^| )$cpu=(\d+)")
        if (-not $cpuUpdates.Success -or [int64]$cpuUpdates.Groups[1].Value -le 0) {
            throw "TSS RSP0 was not switched to task-owned stack on CPU $cpu"
        }
    }

    Send-QemuMonitor -Session $session -Command 'sendkey ctrl-alt-t'
    foreach ($key in @('m', 'e', 'm', 'ret')) {
        Send-QemuMonitor -Session $session -Command "sendkey $key"
    }
    Wait-QemuText -Session $session -Text 'Usable memory:'

    $homeOutputStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "open home`r"
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $homeOutputStart
    Send-QemuMonitor -Session $session -Command 'mouse_move -500 -10'
    Send-QemuMonitor -Session $session -Command 'mouse_button 1'
    Send-QemuMonitor -Session $session -Command 'mouse_button 0'
    Wait-QemuText -Session $session -Text 'GUI: opening memory'

    $graphicsStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "run bin/hello-graphics.elf`r"
    Wait-QemuText -Session $session -Text 'Ring 3: document rendered' -StartIndex $graphicsStart
    Wait-QemuText -Session $session -Text 'Ring 3: graphics surface upload and present passed' -StartIndex $graphicsStart
    Wait-QemuText -Session $session -Text 'Process: user task exited with status 0; address space reclaimed' -StartIndex $graphicsStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $graphicsStart
    Write-Output 'QEMU Ring 3 graphics surface upload/present test passed.'

    $doomBackendStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "run bin/hello-doom-backend.elf`r"
    Wait-QemuText -Session $session -Text 'Ring 3: Doom graphics/input/timing backend passed' -StartIndex $doomBackendStart
    Wait-QemuText -Session $session -Text 'Process: user task exited with status 0; address space reclaimed' -StartIndex $doomBackendStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $doomBackendStart
    Write-Output 'QEMU Doom Ring 3 graphics/input/timing backend test passed.'

    $doomEngineStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "run bin/hello-doom.elf`r"
    Wait-QemuText -Session $session -Text 'zone memory:' -StartIndex $doomEngineStart
    Wait-QemuText -Session $session -Text 'Game mode indeterminate.  No IWAD file was found.' -StartIndex $doomEngineStart
    Wait-QemuText -Session $session -Text 'Process: user task exited with nonzero status; address space reclaimed' -StartIndex $doomEngineStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $doomEngineStart
    Write-Output 'QEMU Doom engine linked, initialized its 6-MiB zone, and handled a missing IWAD.'

    Write-Output 'QEMU graphical/input/paging smoke test passed.'
    } finally {
        Stop-QemuSession -Session $session
    }
}

$session = $null
$filesystemDiskPath = Join-Path $root "target\qemu-test-fs-$([guid]::NewGuid().ToString('N')).img"
$filesystemDiskStream = [System.IO.File]::Open(
    $filesystemDiskPath,
    [System.IO.FileMode]::CreateNew,
    [System.IO.FileAccess]::Write,
    [System.IO.FileShare]::None
)
try {
    $filesystemDiskStream.SetLength(64MB)
} finally {
    $filesystemDiskStream.Dispose()
}
try {
    $session = Start-QemuSession -DisableVideo $true -Cpu 'max,+x2apic' -CpuCount 1 -DiskPath $filesystemDiskPath
    Wait-QemuText -Session $session -Text 'Filesystem: unformatted'
    Wait-QemuText -Session $session -Text 'os> '

    $formatStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "format yes`r"
    Wait-QemuText -Session $session -Text 'Filesystem: FAT16 formatted and mounted' -StartIndex $formatStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $formatStart

    $userFileStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "run bin/hello-fs.elf`r"
    Wait-QemuText -Session $session -Text 'Ring 3: persistent file and streaming I/O passed' -StartIndex $userFileStart
    Wait-QemuText -Session $session -Text 'Process: user task exited with status 0; address space reclaimed' -StartIndex $userFileStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $userFileStart

    $heapStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "run bin/hello-heap.elf`r"
    Wait-QemuText -Session $session -Text 'Ring 3: bounded user heap growth passed' -StartIndex $heapStart
    Wait-QemuText -Session $session -Text 'Process: user task exited with status 0; address space reclaimed' -StartIndex $heapStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $heapStart

    $cRuntimeStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "run bin/hello-cruntime.elf`r"
    Wait-QemuText -Session $session -Text 'stdio-format:-42/2a' -StartIndex $cRuntimeStart
    Wait-QemuText -Session $session -Text 'stdio-error:ok' -StartIndex $cRuntimeStart
    Wait-QemuText -Session $session -Text 'stdio-put:x' -StartIndex $cRuntimeStart
    Wait-QemuText -Session $session -Text 'Ring 3: C allocation, file, and stdio tests passed' -StartIndex $cRuntimeStart
    Wait-QemuText -Session $session -Text 'Process: user task exited with status 0; address space reclaimed' -StartIndex $cRuntimeStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $cRuntimeStart

    $closeHandlesStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "write EXIT.TMP handles-released`r"
    Wait-QemuText -Session $session -Text 'Filesystem: file written' -StartIndex $closeHandlesStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $closeHandlesStart

    $writeStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "write BOOT.TXT survives reboot`r"
    Wait-QemuText -Session $session -Text 'Filesystem: file written' -StartIndex $writeStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $writeStart

    $filesStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "files`r"
    Wait-QemuText -Session $session -Text 'Files: / entries=' -StartIndex $filesStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $filesStart

    $fileOperationsStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "touch UIOPS.TMP`r"
    Wait-QemuText -Session $session -Text 'Filesystem: file created' -StartIndex $fileOperationsStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $fileOperationsStart
    Send-QemuSerial -Session $session -Text "mv UIOPS.TMP UIOPS.REN`r"
    Wait-QemuText -Session $session -Text 'Filesystem: file renamed' -StartIndex $fileOperationsStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $fileOperationsStart
    Send-QemuSerial -Session $session -Text "ls`r"
    Wait-QemuText -Session $session -Text 'UIOPS.REN 0 bytes' -StartIndex $fileOperationsStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $fileOperationsStart
    Send-QemuSerial -Session $session -Text "rm UIOPS.REN`r"
    Wait-QemuText -Session $session -Text 'Filesystem: file deleted' -StartIndex $fileOperationsStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $fileOperationsStart
    $fileListAfterDeleteStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "ls`r"
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $fileListAfterDeleteStart
    $fileListAfterDelete = $session.Output.ToString().Substring($fileListAfterDeleteStart)
    if ($fileListAfterDelete.Contains('UIOPS.REN')) {
        throw "Deleted file UIOPS.REN still appears in the FAT16 directory listing."
    }

    $directoryStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "mkdir APPS/CFG`r"
    Wait-QemuText -Session $session -Text 'Filesystem: directory created' -StartIndex $directoryStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $directoryStart
    Send-QemuSerial -Session $session -Text "write APPS/CFG/BOOT.TXT nested-persistence`r"
    Wait-QemuText -Session $session -Text 'Filesystem: file written' -StartIndex $directoryStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $directoryStart

    $navigationStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "cd APPS`r"
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $navigationStart
    Send-QemuSerial -Session $session -Text "pwd`r"
    Wait-QemuText -Session $session -Text '/APPS' -StartIndex $navigationStart
    Send-QemuSerial -Session $session -Text "ls`r"
    Wait-QemuText -Session $session -Text 'CFG/ directory' -StartIndex $navigationStart
    Send-QemuSerial -Session $session -Text "cd CFG`r"
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $navigationStart
    Send-QemuSerial -Session $session -Text "pwd`r"
    Wait-QemuText -Session $session -Text '/APPS/CFG' -StartIndex $navigationStart
    Send-QemuSerial -Session $session -Text "cat BOOT.TXT`r"
    Wait-QemuText -Session $session -Text 'nested-persistence' -StartIndex $navigationStart
    Send-QemuSerial -Session $session -Text "cd ..`r"
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $navigationStart
    Send-QemuSerial -Session $session -Text "pwd`r"
    Wait-QemuText -Session $session -Text '/APPS' -StartIndex $navigationStart
    Send-QemuSerial -Session $session -Text "cd /`r"
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $navigationStart
    Send-QemuSerial -Session $session -Text "pwd`r"
    Wait-QemuText -Session $session -Text "/`r`n" -StartIndex $navigationStart
    Send-QemuSerial -Session $session -Text "clear`r"
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $navigationStart

    $inputStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "run bin/hello-input.elf`r"
    Wait-QemuText -Session $session -Text 'Ring 3: input service ready' -StartIndex $inputStart
    Send-QemuMonitor -Session $session -Command 'sendkey k'
    Wait-QemuText -Session $session -Text 'Ring 3: key down/up delivery passed' -StartIndex $inputStart
    Wait-QemuText -Session $session -Text 'Process: user task exited with status 0; address space reclaimed' -StartIndex $inputStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $inputStart
    Write-Output 'QEMU Ring 3 focused input-handle/event-delivery test passed.'

    $doomPlatformStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "run bin/hello-doom-platform.elf`r"
    Wait-QemuText -Session $session -Text 'Ring 3: Doom WAD, seek, and clock platform passed' -StartIndex $doomPlatformStart
    Wait-QemuText -Session $session -Text 'Process: user task exited with status 0; address space reclaimed' -StartIndex $doomPlatformStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $doomPlatformStart
    Write-Output 'QEMU Doom WAD/timing platform test passed.'

    Stop-QemuSession -Session $session
    $session = $null

    $session = Start-QemuSession -DisableVideo $true -Cpu 'max,+x2apic' -CpuCount 1 -DiskPath $filesystemDiskPath
    Wait-QemuText -Session $session -Text 'Filesystem: FAT16 mounted'
    Wait-QemuText -Session $session -Text 'os> '
    $listStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "ls`r"
    Wait-QemuText -Session $session -Text 'BOOT.TXT 15 bytes' -StartIndex $listStart
    Wait-QemuText -Session $session -Text 'RING3.TXT 17 bytes' -StartIndex $listStart
    Wait-QemuText -Session $session -Text 'APPS/ directory' -StartIndex $listStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $listStart
    $nestedListStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "ls APPS`r"
    Wait-QemuText -Session $session -Text 'STREAM.BIN 5000 bytes' -StartIndex $nestedListStart
    Wait-QemuText -Session $session -Text 'CFG/ directory' -StartIndex $nestedListStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $nestedListStart
    $nestedReadStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "cat APPS/CFG/BOOT.TXT`r"
    Wait-QemuText -Session $session -Text 'nested-persistence' -StartIndex $nestedReadStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $nestedReadStart
    $readStart = $session.Output.Length
    Send-QemuSerial -Session $session -Text "cat RING3.TXT`r"
    Wait-QemuText -Session $session -Text 'hello from Ring 3' -StartIndex $readStart
    Wait-QemuText -Session $session -Text 'os> ' -StartIndex $readStart
    Write-Output 'QEMU Ring 3 nested-directory, handle, streaming I/O, and persistence test passed.'
} finally {
    if ($null -ne $session) {
        Stop-QemuSession -Session $session
    }
    Remove-Item -LiteralPath $filesystemDiskPath -ErrorAction SilentlyContinue
}

if ($OnlyFilesystem) {
    return
}

$session = $null
try {
    & (Join-Path $root 'build.ps1') -KernelFeatures @('qemu-virtio-blk-test')
    if ($LASTEXITCODE -ne 0) {
        throw "VirtIO block test build failed with exit code $LASTEXITCODE"
    }

    $session = Start-QemuSession -DisableVideo $true -Cpu 'max,+x2apic' -CpuCount 1
    Wait-QemuText -Session $session -Text 'VirtIO block: capacity='
    Wait-QemuText -Session $session -Text 'VirtIO block: sector read/write round-trip passed'
    Wait-QemuText -Session $session -Text 'os> '
    Write-Output 'QEMU VirtIO block sector read/write test passed.'
} finally {
    Stop-QemuSession -Session $session
    & (Join-Path $root 'build.ps1')
    if ($LASTEXITCODE -ne 0) {
        throw "Default kernel rebuild after VirtIO test failed with exit code $LASTEXITCODE"
    }
}

Test-QemuVirtioNet

$session = $null
try {
    $session = Start-QemuSession -DisableVideo $true -Cpu 'max,+x2apic' -CpuCount 1
    Wait-QemuText -Session $session -Text 'Interrupts: x2APIC/IOAPIC active, PIT at 100 Hz'
    Wait-QemuText -Session $session -Text 'SMP: AP scheduling disabled; BSP only'
    Wait-QemuText -Session $session -Text 'Process: isolated user task installed on BSP'
    Wait-QemuText -Session $session -Text 'ELF program: hello from initramfs'
    Wait-QemuText -Session $session -Text 'os> '
    Write-Output 'QEMU single-CPU x2APIC smoke test passed.'
} finally {
    Stop-QemuSession -Session $session
}

$session = $null
try {
    $session = Start-QemuSession -DisableVideo $true -Cpu 'max,-x2apic' -CpuCount 2
    Wait-QemuText -Session $session -Text 'NX and supervisor write-protect enabled'
    Wait-QemuText -Session $session -Text 'serial-only mode'
    Wait-QemuText -Session $session -Text 'Interrupts: xAPIC/IOAPIC active'
    Wait-QemuText -Session $session -Text 'GDT/TSS: per-CPU tables loaded on 2 CPUs'
    Wait-QemuText -Session $session -Text 'Ring 3: contained user exception vector 6'
    Wait-QemuText -Session $session -Text 'Ring 3: syscall return and user-fault containment passed'
    Wait-QemuText -Session $session -Text 'ELF: validated 3 PT_LOAD segments with W^X enforced'
    Wait-QemuText -Session $session -Text 'Process: isolated user task installed on BSP'
    Wait-QemuText -Session $session -Text 'active=2'
    Wait-QemuText -Session $session -Text 'SMP: scheduler active on 2 CPUs'
    Wait-QemuTlbShootdowns -Session $session
    Wait-QemuText -Session $session -Text 'ELF program: hello from initramfs'
    Wait-QemuText -Session $session -Text 'ELF program: resumed after sleep'
    Wait-QemuText -Session $session -Text 'ELF program: second application from initramfs'
    $initialExitText = 'Process: user task exited with status 0; address space reclaimed'
    Wait-QemuTextCount -Session $session -Text $initialExitText -Count 2
    Wait-QemuText -Session $session -Text 'CR3 switching and sibling address-space isolation passed'
    Wait-QemuText -Session $session -Text 'active-address-space tracking and teardown guard passed'
    Wait-QemuText -Session $session -Text 'BSP switched to guarded bootstrap stack'
    Wait-QemuText -Session $session -Text 'kernel RX/R/RW supervisor mappings verified'
    Wait-QemuText -Session $session -Text 'HHDM memory-map range marked non-executable'
    Wait-QemuText -Session $session -Text 'HHDM RAM writable/NX supervisor mapping verified'
    Wait-QemuText -Session $session -Text 'W+X=0 user=0 executable-outside-kernel=0'
    Wait-QemuText -Session $session -Text 'other=0'
    Wait-QemuText -Session $session -Text 'PIT at 100 Hz'
    Wait-QemuText -Session $session -Text 'os> '

    Send-QemuMonitor -Session $session -Command 'sendkey ctrl-alt-t'
    foreach ($key in @('h', 'e', 'l', 'p', 'ret')) {
        Send-QemuMonitor -Session $session -Command "sendkey $key"
    }
    Wait-QemuText -Session $session -Text 'Commands:'
    $taskOutput = Wait-QemuHeapStress -Session $session -ExpectedCpuCount 2
    $cpuTicks = [regex]::Match(
        $taskOutput,
        'CPU ticks: ([^\r\n]+)'
    )
    $cpuOneTick = [regex]::Match($cpuTicks.Groups[1].Value, '(?:^| )1=(\d+)')
    $cpuOneTasks = [regex]::Match(
        $taskOutput,
        'CPU tasks: [^\r\n]*1=(\d+)/(\d+)'
    )
    $heapStress = [regex]::Match(
        $taskOutput,
        'Heap stress: CPUs=(\d+) failures=(\d+)'
    )
    $cpuTssUpdates = [regex]::Match(
        $taskOutput,
        'TSS stack updates: [^\r\n]*1=(\d+)'
    )
    if (-not $cpuTicks.Success -or -not $cpuOneTick.Success -or
        [int64]$cpuOneTick.Groups[1].Value -le 0 -or
        -not $cpuOneTasks.Success -or
        [int64]$cpuOneTasks.Groups[1].Value -le 0 -or
        [int64]$cpuOneTasks.Groups[2].Value -le 0 -or
        -not $cpuTssUpdates.Success -or
        [int64]$cpuTssUpdates.Groups[1].Value -le 0 -or
        -not $heapStress.Success -or
        [int64]$heapStress.Groups[1].Value -ne 2 -or
        [int64]$heapStress.Groups[2].Value -ne 0) {
        throw 'The xAPIC secondary CPU did not run kernel worker tasks'
    }
    Write-Output 'QEMU serial-only/keyboard smoke test passed.'
} finally {
    Stop-QemuSession -Session $session
}

$session = $null
try {
    & (Join-Path $root 'build.ps1') -KernelFeatures @('qemu-apic-rollback-test')
    if ($LASTEXITCODE -ne 0) {
        throw "APIC rollback test build failed with exit code $LASTEXITCODE"
    }

    $session = Start-QemuSession -DisableVideo $true -Cpu 'max,-x2apic' -CpuCount 1
    Wait-QemuText -Session $session -Text 'APIC test: MMIO mappings and APIC_BASE rollback passed'
    Wait-QemuText -Session $session -Text 'APIC: injected setup failure; using legacy PIC'
    Wait-QemuText -Session $session -Text 'Interrupts: PIC fallback active, PIT at 100 Hz'
    Wait-QemuText -Session $session -Text 'SMP: AP scheduling disabled; BSP only'
    Wait-QemuText -Session $session -Text 'Process: isolated user task installed on BSP'
    Wait-QemuText -Session $session -Text 'ELF program: hello from initramfs'
    Wait-QemuText -Session $session -Text 'os> '
    Write-Output 'QEMU injected APIC rollback/PIC fallback test passed.'

    Stop-QemuSession -Session $session
    $session = $null
    & (Join-Path $root 'build.ps1') -KernelFeatures @('qemu-apic-rollback-failure-test')
    if ($LASTEXITCODE -ne 0) {
        throw "APIC rollback-failure test build failed with exit code $LASTEXITCODE"
    }

    $session = Start-QemuSession -DisableVideo $true -Cpu 'max,-x2apic' -CpuCount 1
    Wait-QemuText -Session $session -Text 'APIC: setup rollback failed; halting'
    Read-QemuSerial -Session $session -Milliseconds 1000
    $output = $session.Output.ToString()
    if ($output.Contains('Interrupts: PIC fallback active') -or $output.Contains('os> ')) {
        throw 'Kernel continued after APIC mapping rollback failure'
    }
    Write-Output 'QEMU APIC rollback-failure fail-closed test passed.'
} finally {
    Stop-QemuSession -Session $session
    & (Join-Path $root 'build.ps1')
    if ($LASTEXITCODE -ne 0) {
        throw "Default kernel rebuild failed with exit code $LASTEXITCODE"
    }
}
