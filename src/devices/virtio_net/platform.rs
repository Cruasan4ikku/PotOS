use core::ptr;

use crate::arch;
use os_kernel::memory::{self, FrameAllocator, PAGE_SIZE};
use os_kernel::paging::{PageFlags, PageTableManager};
use os_kernel::pci::{
    self, ConfigAccess, DeviceAddress, PciDevice, VirtioPciCapabilities, VirtioPciRegion,
};

use super::{
    DMA_FRAME_COUNT, DmaFrame, Error, MmioRegion, RX_BUFFER_COUNT, RX_QUEUE_INDEX, TX_QUEUE_INDEX,
    VirtQueue, VirtioNet,
};

const PCI_COMMAND_OFFSET: u8 = 0x04;
const PCI_COMMAND_MEMORY_SPACE: u16 = 1 << 1;
const PCI_COMMAND_BUS_MASTER: u16 = 1 << 2;
const PCI_BAR0_OFFSET: u8 = 0x10;
const PCI_BAR_IO_SPACE: u32 = 1;
const PCI_BAR_MEMORY_TYPE_MASK: u32 = 0x06;
const PCI_BAR_MEMORY_64_BIT: u32 = 0x04;

pub(super) fn initialize(hhdm_offset: u64) -> Result<Option<VirtioNet>, Error> {
    let Some(device) = find_device()? else {
        return Ok(None);
    };
    let capabilities = pci::virtio_pci_capabilities(&mut HardwareConfigAccess, device.address)
        .map_err(Error::Pci)?;
    let regions = map_capabilities(device.address, capabilities, hhdm_offset)?;
    enable_pci_bus_master(device.address);

    let mut network = VirtioNet {
        common: regions[0],
        notify: regions[1],
        device_config: regions[2],
        notify_multiplier: capabilities.notify_multiplier,
        rx_queue: VirtQueue {
            frames: [DmaFrame::EMPTY; 3],
            index: RX_QUEUE_INDEX,
            size: 0,
            notify_offset: 0,
            available_index: 0,
            used_index: 0,
        },
        tx_queue: VirtQueue {
            frames: [DmaFrame::EMPTY; 3],
            index: TX_QUEUE_INDEX,
            size: 0,
            notify_offset: 0,
            available_index: 0,
            used_index: 0,
        },
        rx_buffers: [DmaFrame::EMPTY; RX_BUFFER_COUNT],
        tx_buffer: DmaFrame::EMPTY,
        mac: [0; 6],
    };
    network.configure(hhdm_offset)?;
    Ok(Some(network))
}

fn find_device() -> Result<Option<PciDevice>, Error> {
    let mut found = None;
    let mut duplicate = false;
    arch::x86_64::enumerate_pci_topology(0, |device| {
        if pci::driver_for(&device).is_some_and(|driver| driver.name == "virtio-net") {
            if found.is_some() {
                duplicate = true;
            } else {
                found = Some(device);
            }
        }
    })
    .map_err(Error::Pci)?;
    if duplicate {
        return Err(Error::MultipleDevices);
    }
    Ok(found)
}

struct HardwareConfigAccess;

impl ConfigAccess for HardwareConfigAccess {
    fn read_config_u32(&mut self, address: DeviceAddress, offset: u8) -> u32 {
        arch::x86_64::read_pci_config_u32(address, offset)
    }
}

fn enable_pci_bus_master(address: DeviceAddress) {
    let command = arch::x86_64::read_pci_config_u32(address, PCI_COMMAND_OFFSET) as u16;
    let command = command | PCI_COMMAND_MEMORY_SPACE | PCI_COMMAND_BUS_MASTER;
    arch::x86_64::write_pci_config_u32(address, PCI_COMMAND_OFFSET, u32::from(command));
}

fn map_capabilities(
    address: DeviceAddress,
    capabilities: VirtioPciCapabilities,
    hhdm_offset: u64,
) -> Result<[MmioRegion; 3], Error> {
    let mut bar_bases = [None; 6];
    let mut map_region = |region: VirtioPciRegion| {
        let bar_index = usize::from(region.bar);
        if bar_bases[bar_index].is_none() {
            bar_bases[bar_index] = Some(read_bar_base(address, region.bar)?);
        }
        let physical = bar_bases[bar_index]
            .ok_or(Error::InvalidBar)?
            .checked_add(u64::from(region.offset))
            .ok_or(Error::InvalidBar)?;
        map_mmio_region(physical, region.length, hhdm_offset)
    };
    Ok([
        map_region(capabilities.common)?,
        map_region(capabilities.notify)?,
        map_region(capabilities.device)?,
    ])
}

fn read_bar_base(address: DeviceAddress, bar: u8) -> Result<u64, Error> {
    let mut index = 0u8;
    while index <= bar {
        let offset = PCI_BAR0_OFFSET + index * 4;
        let low = arch::x86_64::read_pci_config_u32(address, offset);
        if low & PCI_BAR_IO_SPACE != 0 {
            return Err(Error::InvalidBar);
        }
        let memory_type = low & PCI_BAR_MEMORY_TYPE_MASK;
        if memory_type == PCI_BAR_MEMORY_64_BIT {
            if index >= 5 || index + 1 == bar {
                return Err(Error::InvalidBar);
            }
            let high = arch::x86_64::read_pci_config_u32(address, offset + 4);
            let base = (u64::from(high) << 32) | u64::from(low & 0xFFFF_FFF0);
            if index == bar {
                return (base != 0).then_some(base).ok_or(Error::InvalidBar);
            }
            index += 2;
        } else {
            if memory_type != 0 {
                return Err(Error::InvalidBar);
            }
            let base = u64::from(low & 0xFFFF_FFF0);
            if index == bar {
                return (base != 0).then_some(base).ok_or(Error::InvalidBar);
            }
            index += 1;
        }
    }
    Err(Error::InvalidBar)
}

fn map_mmio_region(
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

pub(super) fn allocate_dma_frames<const N: usize>(
    hhdm_offset: u64,
) -> Result<[DmaFrame; N], Error> {
    let result = memory::with_global_allocator(|allocator| {
        let mut frames = [DmaFrame::EMPTY; N];
        let mut allocated = 0;
        while allocated < N {
            let physical = match allocator.allocate_frame() {
                Ok(Some(physical)) => physical,
                Ok(None) => {
                    release_dma_frames(allocator, &frames[..allocated])?;
                    return Err(Error::OutOfMemory);
                }
                Err(error) => {
                    release_dma_frames(allocator, &frames[..allocated])?;
                    return Err(Error::Memory(error));
                }
            };
            let virtual_address = match hhdm_alias(hhdm_offset, physical) {
                Ok(address) => address,
                Err(error) => {
                    allocator
                        .release_frame(physical)
                        .map_err(|_| Error::DmaRollbackFailed)?;
                    release_dma_frames(allocator, &frames[..allocated])?;
                    return Err(error);
                }
            };
            frames[allocated] = DmaFrame {
                physical,
                virtual_address,
            };
            allocated += 1;
        }
        for frame in &frames {
            unsafe {
                ptr::write_bytes(frame.virtual_address as *mut u8, 0, PAGE_SIZE as usize);
            }
        }
        Ok(frames)
    })
    .map_err(|_| Error::AllocatorUnavailable)?;
    result
}

fn release_dma_frames(
    allocator: &mut FrameAllocator<'_, '_>,
    frames: &[DmaFrame],
) -> Result<(), Error> {
    let mut physical_frames = [0u64; DMA_FRAME_COUNT];
    if frames.len() > physical_frames.len() {
        return Err(Error::DmaRollbackFailed);
    }
    for (address, frame) in physical_frames.iter_mut().zip(frames) {
        *address = frame.physical;
    }
    allocator
        .release_frames(&physical_frames[..frames.len()])
        .map_err(|_| Error::DmaRollbackFailed)
}

fn hhdm_alias(hhdm_offset: u64, physical_address: u64) -> Result<u64, Error> {
    if physical_address == 0 || physical_address & (PAGE_SIZE - 1) != 0 {
        return Err(Error::DmaAddressInvalid);
    }
    let address = hhdm_offset
        .checked_add(physical_address)
        .ok_or(Error::DmaAddressInvalid)?;
    let upper = address >> 48;
    let sign = (address >> 47) & 1;
    if (sign == 0 && upper != 0) || (sign == 1 && upper != 0xFFFF) {
        return Err(Error::DmaAddressInvalid);
    }
    Ok(address)
}
