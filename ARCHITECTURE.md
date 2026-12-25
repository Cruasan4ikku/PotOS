# PotOS Architecture

## Goal and scope

Build an understandable x86_64 OS for QEMU with isolated user programs, an
interactive shell, and a document-oriented graphical UI. The project is
experimental; it is not a Unix replacement or a general-purpose application
platform.

## Design decisions

### Kernel and isolation

The current kernel is a **modular monolith**: privileged hardware and memory
management stay in the kernel, while applications run in Ring 3 with separate
address spaces. Keep the MMU and page protections. Rust's type system helps
prevent memory errors in safe code; it does not replace hardware isolation or
protect unsafe code and drivers.

For new independent subsystems, prefer user-space services with narrow,
versioned IPC interfaces when isolation, independent restart, or reduced
privilege is useful. Keep essential mechanisms in the kernel. Do not turn every
helper into a service or rewrite existing subsystems solely to change the
architecture.

### Memory and process model

- Maintain supervisor/user page permissions, NX, and W^X; leave the null page
  unmapped.
- User faults should terminate the affected process, not corrupt unrelated
  kernel state.
- Process-owned handles and mappings are released on close or process exit.
- Keep unsafe code at hardware, memory, syscall, and FFI boundaries; state and
  test the invariants at those boundaries.

### User ABI

The shared `os-abi` crate defines syscall numbers, errors, structures, and
versioning. ABI v1 is stable: do not repurpose its numbers, argument
conventions, layouts, error meanings, or ownership rules. Add compatible
features through unused numbers and explicit version or feature negotiation;
incompatible changes require a new ABI version.

On x86_64, `int 0x80` carries the syscall number in RAX, arguments in RDI, RSI,
RDX, and RCX, and returns the result in RAX. Handles are opaque and
process-owned; user pointers are validated and copied rather than exposed as
unrestricted kernel pointers.

### Interactive environment and documents

The shell is a command dispatcher, not an in-kernel compiler. User programs
are built with an external toolchain. A restricted user-space script runtime
may be considered later; a general Rust compiler, kernel hot-patching, and JIT
are out of scope unless a measured need justifies them.

Documents are declarative, versioned data rendered by the UI. Actions are
typed events. Embedded code must run in a restricted user-space runtime with
explicit capabilities, never with ambient kernel privileges.

The GUI command console is opt-in: ordinary typing does not open it. Toggle it
with Ctrl+Alt+T; serial command input remains available independently.

## Current implementation

- **Platform:** Limine UEFI boot on x86_64; QEMU is the supported validation
  environment.
- **Memory and scheduling:** four-level page tables, guarded stacks, SMP
  scheduling, synchronous TLB shootdowns, and isolated Ring 3 tasks. User tasks
  are CPU-pinned; migration is not implemented.
- **ELF and runtime:** static ELF, bounded PIE relocations, one direct shared
  library, per-process heap growth, and a versioned syscall ABI. Transitive
  linking and general dynamic-loader features are unsupported.
- **Storage:** VirtIO block and FAT16 with streaming process-owned handles.
  Writes are ordered with device flushes, but the filesystem is not journaled.
- **Networking:** bounded VirtIO-net/IPv4 services, ARP, DHCP, UDP, DNS A
  records, minimal active TCP, and cleartext HTTP. General IP delivery,
  retransmission, listeners, and HTTPS are not implemented.
- **TLS:** bounded X.509, TLS 1.3 framing, cryptographic primitives, and
  handshake-state components exist. Trust/hostname integration and encrypted
  TCP flights are incomplete; TLS syscalls fail closed, so HTTPS is disabled.
- **UI and devices:** framebuffer desktop, shell, input, typed documents, and
  multiple document-app windows with taskbar switching, independent
  minimize/maximize/close controls, and title-bar dragging. The GUI command
  console is toggled manually with Ctrl+Alt+T. Also includes bounded user
  surfaces, live scheduler-based CPU utilization, allocator-based RAM usage,
  uptime, a basic 4 KiB `.TXT` editor with FAT16 open/save, Intel HDA playback
  with software master-volume control, and a Settings page that reports Limine
  framebuffer details, memory, detected devices, and included applications.
  Physical display resolution is read-only at runtime because Limine selects
  the video mode at boot. Multi-resolution ICO resources for built-in icons
  are in `assets/icons/`. ICO rendering selects the closest uncompressed
  24/32-bit DIB frame and resamples it with alpha; PNG-compressed ICO entries
  are not yet supported. Broader physical hardware support is not validated.
- **Doom:** Doomgeneric is integrated with userland graphics, input, timing,
  WAD access, and sound. A legally obtained IWAD must be supplied separately.

## Source organization

Kernel subsystems are grouped under `src/` (`arch`, `boot`, `devices`,
`memory`, `network`, `process`, `security`, `storage`, and `ui`). Public
facades preserve established Rust module paths while focused implementations
live in submodules.

Userland preserves the `hello_user::syscall` and `hello_user::c_runtime`
facades. Their implementations live under `userland/src/syscall/` and
`userland/src/c_runtime/`; freestanding C runtime code is under
`userland/src/runtime/`, Doom adapters under `userland/src/doom/`, smoke tests
under `userland/smoke/`, and sample binaries under `userland/src/bin/`.

## Ownership and synchronization invariants

- **Physical frames:** the allocator is the source of allocatable frames.
  Callers release only frames they still own, exactly once; capacity or
  validation failures must not silently lose ownership.
- **Mappings:** address spaces own their user mappings and page-table frames.
  Teardown must reject active address spaces, flush translations before
  releasing frames, and retain metadata if reclamation must be retried.
- **Processes:** each CPU owns its scheduler state; process records and exit
  status remain available until consumed. An exited address space is reclaimed
  only after its owning CPU has switched away from it.
- **Shared state:** allocator and heap metadata use cross-CPU synchronization.
  Code holding a lock must not wait for work that needs the same lock. TLB
  shootdowns complete only after target CPUs acknowledge.
- **Events:** keyboard, mouse, and serial queues are bounded SPSC queues. They
  must not be used as multi-producer queues without changing their
  synchronization model.

Treat violated kernel invariants as fatal. Expected resource shortages,
invalid user input, and user faults should return explicit errors or be
contained.

## Roadmap

1. Keep host and QEMU regressions passing while hardening partial
   initialization, cleanup, and expected allocation failures.
2. Introduce service boundaries for new subsystems where process isolation is
   useful; define ownership, capabilities, lifecycle, and versioned IPC before
   expanding the service.
3. Complete user-task lifecycle and cross-CPU ownership before implementing
   migration or broader scheduling.
4. Integrate TLS trust and encrypted transport, with certificate-failure tests,
   before enabling HTTPS.
5. Add persistent document support and richer user interaction only when
   needed by the selected application target.
6. Consider broader hardware support, a restricted script runtime, or JIT only
   against explicit requirements and measurable need.

## Acceptance criteria

For the current kernel milestone:

- Host tests and the documented QEMU matrix pass.
- User mappings cannot access kernel memory; user faults remain contained.
- Process, handle, mapping, and device resources are reclaimed or retain enough
  state for a safe retry.
- Existing ABI v1 behavior and regression assertions remain unchanged.

A browser and browser-based Doom remain long-term goals, not current
compatibility claims. Select a concrete browser version and test environment
before treating that goal as a release requirement.

## Non-goals

- Running all code in Ring 0 or relying on Rust to replace the MMU.
- An in-OS general-purpose Rust compiler or unrestricted kernel extensions.
- A complete Unix/POSIX environment, general hardware support, or a full 3D
  stack.
- Executing document code with ambient kernel privileges.
