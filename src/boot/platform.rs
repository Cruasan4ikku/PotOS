use super::{
    FRAMEBUFFER_REQUEST, MemoryMapError, RSDP_REQUEST, acpi, address_space, arch, elf, framebuffer,
    graphics_service, halt, initramfs, memory, mouse, paging, serial, virtio_blk,
};
use os_kernel::fat16;

#[path = "platform/device_errors.rs"]
mod device_errors;
pub(crate) use device_errors::{
    report_hda_error, report_network_runtime_error, report_virtio_blk_error,
    report_virtio_net_error,
};

pub(super) fn discover_acpi(hhdm_offset: u64) -> Option<acpi::Madt> {
    let Some(response) = RSDP_REQUEST.get_response() else {
        serial::write_str("ACPI: Limine did not provide an RSDP; using legacy PIC\r\n");
        return None;
    };

    serial::write_str("ACPI: RSDP response at ");
    serial::write_hex(response.address() as u64);
    serial::write_str("\r\n");
    let mut read_physical = |physical_address: u64, output: &mut [u8]| {
        let result = memory::with_global_allocator(|allocator| {
            (|| {
                let mut manager = paging::PageTableManager::new(allocator, hhdm_offset)
                    .map_err(|_| acpi::Error::MemoryReadFailed)?;
                let virtual_address = manager
                    .first_free_virtual_page()
                    .map_err(|_| acpi::Error::MemoryReadFailed)?;
                let mut copied = 0;
                while copied < output.len() {
                    let address = physical_address
                        .checked_add(copied as u64)
                        .ok_or(acpi::Error::AddressOverflow)?;
                    let page = address & !(memory::PAGE_SIZE - 1);
                    let offset = (address - page) as usize;
                    let length = (memory::PAGE_SIZE as usize - offset).min(output.len() - copied);
                    manager
                        .map_page(virtual_address, page, paging::PageFlags::ReadOnly)
                        .map_err(|_| acpi::Error::MemoryReadFailed)?;
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            (virtual_address as *const u8).add(offset),
                            output.as_mut_ptr().add(copied),
                            length,
                        );
                    }
                    match manager.unmap_page(virtual_address) {
                        Ok(Some(unmapped)) if unmapped == page => {}
                        _ => {
                            serial::write_str(
                                "ACPI: temporary mapping cleanup failed; halting\r\n",
                            );
                            halt();
                        }
                    }
                    copied += length;
                }
                Ok(())
            })()
        });
        result.map_err(|_| acpi::Error::MemoryReadFailed)?
    };
    let result = acpi::discover_madt(response.address(), hhdm_offset, &mut read_physical);

    match result {
        Ok(madt) => {
            serial::write_str("ACPI: MADT found; LAPIC ");
            serial::write_hex(madt.local_apic_address);
            serial::write_str(", IOAPIC count ");
            serial::write_decimal(madt.io_apic_count as u64);
            serial::write_str("\r\n");
            Some(madt)
        }
        Err(error) => {
            report_acpi_error(error);
            None
        }
    }
}

fn report_acpi_error(error: acpi::Error) {
    let message = match error {
        acpi::Error::AddressOverflow => "ACPI: table address overflow; using legacy PIC\r\n",
        acpi::Error::BadChecksum => "ACPI: table checksum failed; using legacy PIC\r\n",
        acpi::Error::BadRootSignature => "ACPI: invalid root table; using legacy PIC\r\n",
        acpi::Error::BadSignature => "ACPI: invalid table signature; using legacy PIC\r\n",
        acpi::Error::InvalidLength => "ACPI: invalid table length; using legacy PIC\r\n",
        acpi::Error::MalformedEntry => "ACPI: malformed MADT entry; using legacy PIC\r\n",
        acpi::Error::MissingRootTable => "ACPI: root table missing; using legacy PIC\r\n",
        acpi::Error::MemoryReadFailed => "ACPI: physical table read failed; using legacy PIC\r\n",
        acpi::Error::NoMadt => "ACPI: MADT not found; using legacy PIC\r\n",
        acpi::Error::TooManyInterruptOverrides => {
            "ACPI: too many interrupt overrides; using legacy PIC\r\n"
        }
        acpi::Error::TooManyIoApics => "ACPI: too many IOAPICs; using legacy PIC\r\n",
    };
    serial::write_str(message);
}

pub(super) fn report_apic_error(error: arch::x86_64::ApicError) {
    let message = match error {
        arch::x86_64::ApicError::CpuUnsupported => {
            "APIC: CPU/local APIC could not be enabled; using legacy PIC\r\n"
        }
        arch::x86_64::ApicError::X2ApicUnsupported => {
            "APIC: local APIC ID cannot be routed by IOAPIC; using legacy PIC\r\n"
        }
        arch::x86_64::ApicError::InvalidLocalApicAddress => {
            "APIC: invalid local APIC address; using legacy PIC\r\n"
        }
        arch::x86_64::ApicError::InvalidIoApicAddress => {
            "APIC: invalid IOAPIC address/range; using legacy PIC\r\n"
        }
        arch::x86_64::ApicError::MissingIoApic => {
            "APIC: MADT contains no IOAPIC; using legacy PIC\r\n"
        }
        arch::x86_64::ApicError::InvalidOverrideFlags => {
            "APIC: invalid interrupt override flags; using legacy PIC\r\n"
        }
        arch::x86_64::ApicError::MissingIoApicRoute => {
            "APIC: required IRQ has no IOAPIC route; using legacy PIC\r\n"
        }
        arch::x86_64::ApicError::OverlappingIoApicRanges => {
            "APIC: overlapping IOAPIC GSI ranges; using legacy PIC\r\n"
        }
        arch::x86_64::ApicError::Paging(_) => {
            "APIC: could not map controller registers; using legacy PIC\r\n"
        }
        arch::x86_64::ApicError::RollbackFailed => "APIC: setup rollback failed; halting\r\n",
        #[cfg(feature = "qemu-apic-rollback-test")]
        arch::x86_64::ApicError::InjectedFailure => {
            "APIC: injected setup failure; using legacy PIC\r\n"
        }
    };
    serial::write_str(message);
}

pub(super) fn discover_pci_topology() {
    let summary = match arch::x86_64::enumerate_pci_topology(0, |device| {
        serial::write_str("PCI: ");
        serial::write_decimal(u64::from(device.address.bus));
        serial::write_str(":");
        serial::write_decimal(u64::from(device.address.device));
        serial::write_str(".");
        serial::write_decimal(u64::from(device.address.function));
        serial::write_str(" vendor=");
        serial::write_hex(u64::from(device.vendor_id));
        serial::write_str(" device=");
        serial::write_hex(u64::from(device.device_id));
        serial::write_str(" class=");
        serial::write_hex(u64::from(device.class_code));
        serial::write_str(" subclass=");
        serial::write_hex(u64::from(device.subclass));
        serial::write_str(" prog-if=");
        serial::write_hex(u64::from(device.programming_interface));
        serial::write_str("\r\n");
        if device.class_code == 0x0C && device.subclass == 0x03 {
            serial::write_str("PCI: USB controller detected\r\n");
        }
        if let Some(driver) = os_kernel::pci::driver_for(&device) {
            serial::write_str("PCI: driver match=");
            serial::write_str(driver.name);
            serial::write_str("\r\n");
        }
    }) {
        Ok(summary) => summary,
        Err(os_kernel::pci::Error::OutputBufferTooSmall) => {
            serial::write_str("PCI: bus device capacity exceeded\r\n");
            halt();
        }
        Err(
            os_kernel::pci::Error::InvalidCapabilityChain
            | os_kernel::pci::Error::InvalidVirtioCapability
            | os_kernel::pci::Error::MissingVirtioCapability,
        ) => {
            serial::write_str("PCI: unexpected topology enumeration error\r\n");
            halt();
        }
    };
    serial::write_str("PCI: bus scan complete; buses=");
    serial::write_decimal(summary.buses_scanned as u64);
    serial::write_str(" devices=");
    serial::write_decimal(summary.devices_found as u64);
    serial::write_str("\r\n");
}

pub(crate) fn report_fat16_error(error: fat16::Error<virtio_blk::Error>) {
    if let fat16::Error::Device(device_error) = error {
        serial::write_str("Filesystem: block I/O failed\r\n");
        report_virtio_blk_error(device_error);
        return;
    }

    let message = match error {
        fat16::Error::Unformatted => "Filesystem: unformatted\r\n",
        fat16::Error::InvalidBootSector => "Filesystem: invalid boot sector\r\n",
        fat16::Error::InvalidGeometry => "Filesystem: invalid volume geometry\r\n",
        fat16::Error::UnsupportedVolume => "Filesystem: unsupported volume size\r\n",
        fat16::Error::InvalidName => "Filesystem: invalid path or 8.3 component\r\n",
        fat16::Error::NotFound => "Filesystem: path not found\r\n",
        fat16::Error::NotRegularFile => "Filesystem: path is not a regular file\r\n",
        fat16::Error::NotDirectory => "Filesystem: path component is not a directory\r\n",
        fat16::Error::AlreadyExists => "Filesystem: entry already exists\r\n",
        fat16::Error::NoSpace => "Filesystem: disk is full\r\n",
        fat16::Error::DirectoryFull => "Filesystem: directory is full\r\n",
        fat16::Error::FileTooLarge => "Filesystem: file is too large\r\n",
        fat16::Error::BufferTooSmall => "Filesystem: file exceeds the read buffer\r\n",
        fat16::Error::OutOfMemory => "Filesystem: out of memory while checking the FAT\r\n",
        fat16::Error::CorruptFat => "Filesystem: corrupt FAT chain\r\n",
        fat16::Error::CommitStateUnknown => {
            "Filesystem: file update status is uncertain; reopen the file\r\n"
        }
        fat16::Error::RollbackFailed => "Filesystem: write failed and rollback was incomplete\r\n",
        fat16::Error::Device(_) => unreachable!(),
    };
    serial::write_str(message);
}

pub(super) fn initialize_mouse(graphics_available: bool) -> Option<mouse::Mouse> {
    if !graphics_available {
        return None;
    }

    match mouse::Mouse::initialize() {
        Ok(mouse) => {
            serial::write_str("Input: PS/2 mouse initialized\r\n");
            Some(mouse)
        }
        Err(mouse::Error::ControllerTimeout) => {
            serial::write_str("Input: PS/2 controller timed out; mouse disabled\r\n");
            None
        }
        Err(mouse::Error::DeviceTimeout) => {
            serial::write_str("Input: PS/2 mouse timed out; mouse disabled\r\n");
            None
        }
        Err(mouse::Error::DeviceRejected) => {
            serial::write_str("Input: PS/2 mouse rejected initialization; mouse disabled\r\n");
            None
        }
    }
}

pub(super) fn initialize_display() -> Option<framebuffer::Console<'static>> {
    let Some(response) = FRAMEBUFFER_REQUEST.get_response() else {
        serial::write_str("Graphics: Limine did not provide a framebuffer; serial-only mode\r\n");
        return None;
    };
    let Some(framebuffer) = response.framebuffers().next() else {
        serial::write_str("Graphics: no framebuffer available; serial-only mode\r\n");
        return None;
    };

    match framebuffer::Console::new(framebuffer) {
        Ok(display) => {
            graphics_service::initialize(
                display.address(),
                display.width() as u32,
                display.height() as u32,
                display.pitch() as u32,
            );
            serial::write_str("Graphics: framebuffer initialized\r\n");
            Some(display)
        }
        Err(error) => {
            report_framebuffer_error(error);
            None
        }
    }
}

fn report_framebuffer_error(error: framebuffer::Error) {
    let message = match error {
        framebuffer::Error::UnsupportedPixelFormat => {
            "Graphics: unsupported framebuffer pixel format; serial-only mode\r\n"
        }
        framebuffer::Error::InvalidDimensions => {
            "Graphics: invalid framebuffer dimensions; serial-only mode\r\n"
        }
        framebuffer::Error::InvalidPitch => {
            "Graphics: invalid framebuffer pitch; serial-only mode\r\n"
        }
        framebuffer::Error::InvalidColorMasks => {
            "Graphics: invalid framebuffer color masks; serial-only mode\r\n"
        }
        framebuffer::Error::AddressOverflow => {
            "Graphics: invalid framebuffer address range; serial-only mode\r\n"
        }
        framebuffer::Error::BackbufferAllocation => {
            "Graphics: could not allocate framebuffer backbuffer; serial-only mode\r\n"
        }
    };
    serial::write_str(message);
}

pub(super) fn verify_and_zero_frame(frame: u64, hhdm_offset: u64) -> Result<(), ()> {
    if frame == 0 || frame % memory::PAGE_SIZE != 0 {
        return Err(());
    }

    let virtual_address = hhdm_offset.checked_add(frame).ok_or(())?;
    let last_byte_address = virtual_address
        .checked_add(memory::PAGE_SIZE - 1)
        .ok_or(())?;
    let page = virtual_address as *mut u8;
    let last_byte = last_byte_address as *mut u8;

    // The allocator selects only usable pages and Limine's HHDM maps physical
    // memory at this offset; the checked address stays within the selected page.
    unsafe {
        core::ptr::write_bytes(page, 0, memory::PAGE_SIZE as usize);
        core::ptr::write_volatile(page, 0xA5);
        core::ptr::write_volatile(last_byte, 0x5A);
        let first_value = core::ptr::read_volatile(page);
        let last_value = core::ptr::read_volatile(last_byte);
        core::ptr::write_bytes(page, 0, memory::PAGE_SIZE as usize);

        if first_value != 0xA5 || last_value != 0x5A {
            return Err(());
        }
    }

    Ok(())
}

pub(super) fn report_memory_error(error: MemoryMapError) {
    let message = match error {
        MemoryMapError::AddressOverflow => "Memory: invalid region address\r\n",
        MemoryMapError::DoubleFree => "Memory: frame was released more than once\r\n",
        MemoryMapError::FrameNotAllocated => {
            "Memory: attempted to release an unallocated frame\r\n"
        }
        MemoryMapError::InvalidFrame => "Memory: attempted to release an invalid frame\r\n",
        MemoryMapError::RecycleListFull => "Memory: recycled-frame list is full\r\n",
        MemoryMapError::RegionCountOverflow => "Memory: region count overflow\r\n",
        MemoryMapError::UsableMemoryOverflow => "Memory: usable memory size overflow\r\n",
    };
    serial::write_str(message);
}

pub(super) fn report_heap_error(error: os_kernel::heap::Error) {
    let message = match error {
        os_kernel::heap::Error::AlreadyInitialized => "Heap: initialized more than once\r\n",
        os_kernel::heap::Error::InvalidBackingMemory => "Heap: invalid backing memory\r\n",
        os_kernel::heap::Error::BitmapTooSmall => "Heap: allocation bitmap is too small\r\n",
        os_kernel::heap::Error::OutOfMemory => "Heap: physical backing memory is exhausted\r\n",
        os_kernel::heap::Error::Paging(_) => "Heap: could not map heap pages\r\n",
        os_kernel::heap::Error::MemoryMap(_) => "Heap: physical frame operation failed\r\n",
        os_kernel::heap::Error::RollbackFailed => "Heap: failed to roll back partial growth\r\n",
    };
    serial::write_str(message);
}

pub(super) fn report_paging_error(error: paging::Error) {
    let message = match error {
        paging::Error::AddressNotCanonical => "Memory: paging address is not canonical\r\n",
        paging::Error::AddressNotAligned => "Memory: paging address is not aligned\r\n",
        paging::Error::AlreadyMapped => "Memory: paging address is already mapped\r\n",
        paging::Error::PhysicalAddressOutOfRange => {
            "Memory: paging physical address is out of range\r\n"
        }
        paging::Error::OutOfMemory => "Memory: no physical frame for paging\r\n",
        paging::Error::FrameReuseFailed => "Memory: released frame was not reused\r\n",
        paging::Error::NxUnsupported => "Memory: CPU does not support NX page protection\r\n",
        paging::Error::ProtectionSetupFailed => {
            "Memory: could not enable NX or supervisor write-protect\r\n"
        }
        paging::Error::OwnedTableCapacityExceeded => {
            "Memory: page-table ownership tracking is full\r\n"
        }
        paging::Error::PageTablesNotReclaimed => {
            "Memory: empty page-table frames were not reclaimed\r\n"
        }
        paging::Error::UnsupportedPagingMode => "Memory: five-level paging is unsupported\r\n",
        paging::Error::InvalidHhdm => "Memory: invalid HHDM address\r\n",
        paging::Error::NoFreeVirtualAddress => {
            "Memory: no free virtual address for paging test\r\n"
        }
        paging::Error::HugePageConflict => {
            "Memory: paging operation conflicts with a huge page\r\n"
        }
        paging::Error::PageTableCorrupted => "Memory: page-table parent entry is inconsistent\r\n",
        paging::Error::StackRollbackFailed => {
            "Memory: failed to roll back kernel stack mappings\r\n"
        }
        paging::Error::KernelPermissionsMismatch => {
            "Memory: kernel image page permissions do not match RX/R/RW policy\r\n"
        }
        paging::Error::HhdmPermissionsMismatch(actual) => {
            serial::write_str("Memory: HHDM RAM permissions mismatch; actual=");
            match actual {
                Some(permissions) => {
                    serial::write_str(if permissions.writable { "RW" } else { "RO" });
                    serial::write_str(if permissions.executable { "/X" } else { "/NX" });
                    serial::write_str(if permissions.user_accessible {
                        "/user\r\n"
                    } else {
                        "/supervisor\r\n"
                    });
                }
                None => serial::write_str("unmapped\r\n"),
            }
            "Memory: HHDM RAM page permissions do not match RW/NX supervisor policy\r\n"
        }
        paging::Error::HhdmOverlapsKernel => {
            "Memory: HHDM virtual range overlaps the kernel image\r\n"
        }
        paging::Error::MemoryMap(_) => "Memory: could not allocate paging structures\r\n",
    };
    serial::write_str(message);
}

pub(super) fn report_address_space_error(error: address_space::Error) {
    let message = match error {
        address_space::Error::AddressNotCanonical => {
            "Memory: user address is not canonical or outside user space\r\n"
        }
        address_space::Error::AddressNotAligned => "Memory: user address is not page-aligned\r\n",
        address_space::Error::AlreadyMapped => "Memory: user virtual address is already mapped\r\n",
        address_space::Error::OutOfMemory => "Memory: no physical frame for user address space\r\n",
        address_space::Error::PageTableCapacityExceeded => {
            "Memory: user page-table capacity is exhausted\r\n"
        }
        address_space::Error::UserPageCapacityExceeded => {
            "Memory: user page capacity is exhausted\r\n"
        }
        address_space::Error::InvalidHhdm => {
            "Memory: invalid HHDM while creating user address space\r\n"
        }
        address_space::Error::InvalidPhysicalAddress => {
            "Memory: invalid physical frame for user address space\r\n"
        }
        address_space::Error::InvalidPagePermissions => {
            "Memory: user address-space permissions are incorrect\r\n"
        }
        address_space::Error::InvalidCpu => "Memory: invalid CPU index for user address space\r\n",
        address_space::Error::AlreadyActiveOnCpu => {
            "Memory: address space is already active on this CPU\r\n"
        }
        address_space::Error::AddressSpaceNotActive => {
            "Memory: address space is not active on this CPU\r\n"
        }
        address_space::Error::AddressSpaceActive => {
            "Memory: cannot destroy an address space active on a CPU\r\n"
        }
        address_space::Error::AddressSpaceDestroying => {
            "Memory: cannot activate an address space being destroyed\r\n"
        }
        address_space::Error::Paging(_) => {
            "Memory: page-table operation failed for user address space\r\n"
        }
        address_space::Error::MemoryMap(_) => {
            "Memory: frame allocator failed for user address space\r\n"
        }
    };
    serial::write_str(message);
}

pub(super) fn report_initramfs_error(error: initramfs::Error) {
    let message = match error {
        initramfs::Error::MalformedArchive => "Initramfs: malformed newc archive\r\n",
        initramfs::Error::FileNotFound => "Initramfs: requested file is missing\r\n",
        initramfs::Error::DuplicateFile => "Initramfs: duplicate requested file entries\r\n",
        initramfs::Error::NotRegularFile => "Initramfs: requested file is not regular\r\n",
        initramfs::Error::ArchiveTooLarge => "Initramfs: archive exceeds the size limit\r\n",
        initramfs::Error::FileTooLarge => "Initramfs: archive entry exceeds the size limit\r\n",
        initramfs::Error::BadChecksum => "Initramfs: archive entry checksum failed\r\n",
    };
    serial::write_str(message);
}

pub(super) fn report_elf_error(error: elf::Error) {
    match error {
        elf::Error::AddressSpace(error) => report_address_space_error(error),
        elf::Error::InvalidHeader => serial::write_str("ELF: invalid ELF64 header\r\n"),
        elf::Error::UnsupportedElf => {
            serial::write_str("ELF: expected x86_64 ET_EXEC or supported standalone ET_DYN PIE\r\n")
        }
        elf::Error::UnsupportedDynamicFeatures => {
            serial::write_str("ELF: unsupported dynamic linking, TLS, or dynamic tag\r\n")
        }
        elf::Error::InvalidDynamicSymbolTable => {
            serial::write_str("ELF: malformed dynamic symbol, string, or hash table\r\n")
        }
        elf::Error::InvalidDependencyName => {
            serial::write_str("ELF: invalid shared-library dependency name\r\n")
        }
        elf::Error::TooManyDependencies => {
            serial::write_str("ELF: only one direct shared-library dependency is supported\r\n")
        }
        elf::Error::InvalidSharedObject => {
            serial::write_str("ELF: shared object does not satisfy the loader contract\r\n")
        }
        elf::Error::UnsupportedDynamicSymbol => serial::write_str(
            "ELF: only default-visible global function/object symbols are supported\r\n",
        ),
        elf::Error::UnresolvedSymbol => {
            serial::write_str("ELF: shared-library symbol could not be resolved\r\n")
        }
        elf::Error::UnsupportedRelocation => {
            serial::write_str("ELF: unsupported R_X86_64_RELATIVE/GLOB_DAT relocation\r\n")
        }
        elf::Error::InvalidDynamicSection => {
            serial::write_str("ELF: malformed or unsupported PT_DYNAMIC relocation table\r\n")
        }
        elf::Error::InvalidRelocation => serial::write_str(
            "ELF: relocation target or addend is outside writable user memory\r\n",
        ),
        elf::Error::MalformedProgramHeaders => {
            serial::write_str("ELF: malformed program-header table\r\n")
        }
        elf::Error::TooManyProgramHeaders | elf::Error::TooManyLoadSegments => {
            serial::write_str("ELF: program-header limit exceeded\r\n")
        }
        elf::Error::TooManyImagePages => serial::write_str("ELF: image exceeds page limit\r\n"),
        elf::Error::InvalidLoadSegment => {
            serial::write_str("ELF: invalid or out-of-range PT_LOAD segment\r\n")
        }
        elf::Error::WritableExecutableSegment => {
            serial::write_str("ELF: writable-executable segment rejected\r\n")
        }
        elf::Error::ExecutableStack => serial::write_str("ELF: executable stack rejected\r\n"),
        elf::Error::OverlappingSegments => {
            serial::write_str("ELF: PT_LOAD segments overlap at page granularity\r\n")
        }
        elf::Error::EntryNotExecutable => {
            serial::write_str("ELF: entry point is not in executable file-backed memory\r\n")
        }
    }
}
