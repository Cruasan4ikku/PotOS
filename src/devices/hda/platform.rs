use os_kernel::memory::{self};
use os_kernel::paging::{PageFlags, PageTableManager};
use os_kernel::pci::{DeviceAddress, PciDevice};

use crate::arch;

use super::*;

pub(super) fn find_controller() -> Result<Option<PciDevice>, Error> {
    let mut found = None;
    let mut duplicate = false;
    arch::x86_64::enumerate_pci_topology(0, |device| {
        if pci::is_hda_controller(&device) {
            if found.is_some() {
                duplicate = true;
            } else {
                found = Some(device);
            }
        }
    })
    .map_err(Error::Pci)?;
    if duplicate {
        return Err(Error::MultipleControllers);
    }
    Ok(found)
}

pub(super) fn enable_pci_bus_master(address: DeviceAddress) {
    let command = arch::x86_64::read_pci_config_u32(address, PCI_COMMAND_OFFSET) as u16;
    let command = command | PCI_COMMAND_MEMORY_SPACE | PCI_COMMAND_BUS_MASTER;
    arch::x86_64::write_pci_config_u32(address, PCI_COMMAND_OFFSET, u32::from(command));
}

pub(super) fn read_bar_base(address: DeviceAddress, bar: u8) -> Result<u64, Error> {
    if bar >= 6 {
        return Err(Error::InvalidBar);
    }
    let low = arch::x86_64::read_pci_config_u32(address, PCI_BAR0_OFFSET + bar * 4);
    if low & PCI_BAR_IO_SPACE != 0 {
        return Err(Error::InvalidBar);
    }

    let memory_type = low & PCI_BAR_MEMORY_TYPE_MASK;
    let base = if memory_type == PCI_BAR_MEMORY_64_BIT {
        if bar >= 5 {
            return Err(Error::InvalidBar);
        }
        let high = arch::x86_64::read_pci_config_u32(address, PCI_BAR0_OFFSET + (bar + 1) * 4);
        (u64::from(high) << 32) | u64::from(low & PCI_BAR_ADDRESS_MASK)
    } else if memory_type == 0 {
        u64::from(low & PCI_BAR_ADDRESS_MASK)
    } else {
        return Err(Error::InvalidBar);
    };
    if base == 0 || base.checked_add(u64::from(HDA_REGISTER_SPACE)).is_none() {
        return Err(Error::InvalidBar);
    }
    Ok(base)
}

pub(super) fn map_mmio_region(
    physical_address: u64,
    length: u32,
    hhdm_offset: u64,
) -> Result<MmioRegion, Error> {
    if length == 0 {
        return Err(Error::InvalidMmioRegion);
    }
    let page_base = physical_address & !(PAGE_SIZE - 1);
    let offset = physical_address - page_base;
    let total_length = offset
        .checked_add(u64::from(length))
        .ok_or(Error::InvalidMmioRegion)?;
    let page_count =
        usize::try_from(total_length.div_ceil(PAGE_SIZE)).map_err(|_| Error::InvalidMmioRegion)?;
    let result = memory::with_global_allocator(|allocator| {
        let mut manager = PageTableManager::new(allocator, hhdm_offset).map_err(Error::Paging)?;
        let virtual_base = manager
            .find_free_virtual_range(page_count)
            .map_err(Error::Paging)?;
        let mut mapped = 0;
        while mapped < page_count {
            let physical = page_base + mapped as u64 * PAGE_SIZE;
            let virtual_address = virtual_base + mapped as u64 * PAGE_SIZE;
            if let Err(error) = manager.map_page(virtual_address, physical, PageFlags::Device) {
                for rollback in (0..mapped).rev() {
                    let rollback_virtual = virtual_base + rollback as u64 * PAGE_SIZE;
                    let rollback_physical = page_base + rollback as u64 * PAGE_SIZE;
                    if manager.unmap_page(rollback_virtual) != Ok(Some(rollback_physical)) {
                        return Err(Error::MmioMapRollbackFailed);
                    }
                }
                return Err(Error::Paging(error));
            }
            mapped += 1;
        }
        let mapped_address = virtual_base
            .checked_add(offset)
            .ok_or(Error::InvalidMmioRegion)?;
        Ok(MmioRegion {
            base: usize::try_from(mapped_address).map_err(|_| Error::InvalidMmioRegion)?,
            length: length as usize,
        })
    })
    .map_err(|_| Error::AllocatorUnavailable)?;
    result
}

pub(super) fn wait_for_reset_state(registers: &MmioRegion, asserted: bool) -> Result<bool, Error> {
    for _ in 0..RESET_TIMEOUT_SPINS {
        if (registers.read_u32(HDA_GCTL_OFFSET)? & HDA_GCTL_RESET != 0) == asserted {
            return Ok(true);
        }
        core::hint::spin_loop();
    }
    Ok(false)
}

pub(super) fn delay_after_reset() {
    for _ in 0..100_000 {
        core::hint::spin_loop();
    }
}
