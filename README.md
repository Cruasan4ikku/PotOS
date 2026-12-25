# PotOS

A small `no_std` x86_64 operating system for QEMU, booted through Limine UEFI.
It combines a Rust kernel, isolated Ring 3 programs, a serial shell, and a
framebuffer-based document UI. See [ARCHITECTURE.md](./ARCHITECTURE.md) for
design decisions and the roadmap.

## Current capabilities

- **Kernel:** four-level paging, W^X mappings, physical-frame allocation,
  guarded stacks, APIC/PIC interrupt handling, and per-CPU scheduling.
- **Processes:** isolated user address spaces, checked syscalls, fault
  containment, process-owned handles, and ELF `ET_EXEC`/bounded `ET_DYN`
  loading. Dynamic loading supports one direct shared-library dependency.
- **Storage:** VirtIO block with FAT16, nested directories, streaming file
  handles, and persistence across reboot. FAT16 is not journaled.
- **Networking:** VirtIO-net, bounded IPv4/UDP, ARP, DHCP, user-space UDP
  sockets, DNS A-record lookup, minimal outgoing TCP, and cleartext HTTP.
  General-purpose networking and HTTPS are not supported.
- **Graphics and input:** a dark desktop with clickable application icons,
  multiple framed app windows with taskbar switching and title-bar dragging,
  a Start menu and taskbar, document rendering, keyboard and mouse input, live
  CPU utilization, allocator-based RAM usage, uptime, and bounded user-owned
  graphics surfaces. The GUI command console opens only when toggled with
  `Ctrl+Alt+T`; typing alone does not open it.
- **Settings:** current Limine framebuffer mode and format, available memory,
  detected devices and included applications; software audio volume controls.
  Physical display resolution is read-only while running and selected at boot.
- **Audio:** Intel HDA playback with bounded process-owned PCM queues and a
  software master-volume setting.
- **Userland:** a small Rust runtime and limited freestanding C runtime; this is
  not a complete libc or general-purpose application environment.

TLS parsing, cryptographic primitives, and handshake components exist, but the
TLS syscalls fail closed. HTTPS is not available. Doomgeneric can run with a
user-supplied IWAD; no game data is included.

## Screenshots

![PotOS desktop](docs/screenshots/desktop.png)
*Desktop and application launcher.*

![PotOS desktop with multiple application windows](docs/screenshots/desktop-apps.png)
*Files, Settings, Memory, and the command reference open together.*

![PotOS Files application](docs/screenshots/files-app.png)
*The Files app browsing a user-provided FAT16 disk; no WAD data is included in the repository.*

## Shell commands

The shell supports `help`, `clear`, `pwd`, `cd [PATH]`, `mem`, `disk`,
`uptime`, `tasks`, `ps`, `format yes`, `ls [PATH]`, `mkdir PATH`,
`touch PATH`, `rm PATH`, `mv SOURCE DESTINATION`, `cat PATH`,
`write PATH CONTENT`, `files`, `alloc`, `run [PATH] [ARG ...]`, `wait PID`,
`edit [PATH]`, `open home`, `open memory`, `shutdown`, `reboot`, `fault`,
and `halt`.
In the graphical UI, press `Ctrl+Alt+T` to show or hide the command console.
Filesystem paths are relative to the current directory unless they start
with `/`; `cd` without a path returns to the FAT16 root. `run` loads programs
from the initramfs and passes `argc`/`argv` in the initial `rdi`/`rsi`
registers (`argv[0]` is the executable path). `wait PID` reports the signed
exit status. Single/double quotes and backslash escaping are supported.
FAT16 supports short 8.3 names (no long filenames); `mv` renames regular files
within the same directory, and `rm` removes regular files only. The Files
application lists the current FAT16 directory, supports create/rename/delete
through its toolbar, opens directories on double-click, launches `.ELF` files,
opens `.TXT` files in the editor, and previews `.ICO` files.
The file list shows each 8.3 name and its extension in separate columns.
The editor supports files up to 4 KiB, appends `.TXT` when a new save name has
no extension, and provides keyboard editing, mouse caret placement, and saving
with `Ctrl+S` or its toolbar. Its themed 16x16 file icons use embedded `.ICO`
thumbnails where supported; the drive card reports FAT16 cluster usage and
volume capacity.
Network commands include
`net config IP/PREFIX GATEWAY`,
`net resolve IP`, `net dhcp`, `net dns NAME`, `net udp listen PORT`,
`net udp send SOURCE_PORT IPv4 DEST_PORT PAYLOAD`, and
`net http IPv4 [PATH]`.

The desktop's Terminal, Files, Editor, Settings, System, and Doom tiles are
visible. Files, the basic text editor, and system settings are implemented.

To run Doom, place a legally obtained WAD on the FAT16 disk and launch
`run bin/hello-doom.elf`. The Windows helper can import a local IWAD:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\import-doom-iwad.ps1 `
  -WadPath "C:\path\to\DOOM.WAD"
```

## Source layout

Kernel code is organized under `src/` by subsystem. Userland Rust API facades
are `userland/src/syscall.rs` and `userland/src/c_runtime.rs`; implementations
are grouped under their matching directories. C runtime sources are in
`userland/src/runtime/`, Doom adapters in `userland/src/doom/`, C smoke tests
in `userland/smoke/`, and Rust sample programs in `userland/src/bin/`.

## Build and test

Requirements: Rust stable with the `x86_64-unknown-none` target, QEMU with
x86_64 UEFI firmware, Clang, and Windows PowerShell.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\build.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File .\run.ps1
```

Run host tests and the QEMU regression suite:

```powershell
cargo +stable-x86_64-pc-windows-gnu test --target x86_64-pc-windows-gnu
powershell -NoProfile -ExecutionPolicy Bypass -File .\test-qemu.ps1
```

The QEMU suite covers single- and multi-CPU boots, process isolation and
reclamation, syscalls, storage persistence, input, and bounded networking.
Run only the C runtime/file/WAD smoke test with:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\test-qemu.ps1 -OnlyCRuntime
```

The build script downloads and verifies the pinned Limine UEFI binaries, then
stages the boot image in `target\esp`, including license and third-party notices
for the bundled kernel, Doom program, font, Limine bootloader, and embedded
icons. See [THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md) for icon
attributions and license status.

## License

PotOS-authored code is licensed under GNU GPL version 2 only; see
[LICENSE](./LICENSE).
Third-party code and bundled assets retain their own licenses and notices.
The embedded icon attributions and unresolved license checks are listed in
[THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md). In particular,
`assets/icons/game.ico` is a Font Awesome Free icon under CC BY 4.0; its
attribution and modifications are documented in the notices file.
The Doom source includes a GPL-2.0 license and GPL source headers; see
[`third_party/doomgeneric/LICENSE`](./third_party/doomgeneric/LICENSE). Its
historical [`README.TXT`](./third_party/doomgeneric/README.TXT) also contains
non-profit-use wording, which must be reconciled before distribution. The IBM
Plex Mono font remains under the SIL Open Font License; see
[`assets/fonts/OFL-IBM-Plex-Mono.txt`](./assets/fonts/OFL-IBM-Plex-Mono.txt).
User-supplied Doom WAD files are not part of the project distribution; local
`DOOM\*.WAD` files are ignored by Git.
