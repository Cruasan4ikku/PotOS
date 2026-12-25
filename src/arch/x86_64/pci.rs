use core::sync::atomic::{AtomicBool, Ordering};

use os_kernel::pci::{self, ConfigAccess, DeviceAddress, PciDevice};

use super::io::{inl, outl};
use super::{disable_interrupts, restore_interrupts};

const PCI_CONFIG_ADDRESS_PORT: u16 = 0x0CF8;
const PCI_CONFIG_DATA_PORT: u16 = 0x0CFC;

static PCI_CONFIG_LOCK: AtomicBool = AtomicBool::new(false);

struct PciConfigPorts;

impl ConfigAccess for PciConfigPorts {
    fn read_config_u32(&mut self, address: DeviceAddress, offset: u8) -> u32 {
        let _guard = PciConfigGuard::acquire();
        unsafe {
            outl(PCI_CONFIG_ADDRESS_PORT, pci_config_address(address, offset));
            inl(PCI_CONFIG_DATA_PORT)
        }
    }
}

struct PciConfigGuard {
    interrupts_enabled: bool,
}

impl PciConfigGuard {
    fn acquire() -> Self {
        let mut interrupts_enabled = disable_interrupts();
        while PCI_CONFIG_LOCK.swap(true, Ordering::Acquire) {
            restore_interrupts(interrupts_enabled);
            core::hint::spin_loop();
            interrupts_enabled = disable_interrupts();
        }
        Self { interrupts_enabled }
    }
}

impl Drop for PciConfigGuard {
    fn drop(&mut self) {
        PCI_CONFIG_LOCK.store(false, Ordering::Release);
        restore_interrupts(self.interrupts_enabled);
    }
}

fn pci_config_address(address: DeviceAddress, offset: u8) -> u32 {
    0x8000_0000
        | (u32::from(address.bus) << 16)
        | (u32::from(address.device) << 11)
        | (u32::from(address.function) << 8)
        | (u32::from(offset) & 0xFC)
}

pub fn read_pci_config_u32(address: DeviceAddress, offset: u8) -> u32 {
    PciConfigPorts.read_config_u32(address, offset)
}

pub fn write_pci_config_u32(address: DeviceAddress, offset: u8, value: u32) {
    let _guard = PciConfigGuard::acquire();
    unsafe {
        outl(PCI_CONFIG_ADDRESS_PORT, pci_config_address(address, offset));
        outl(PCI_CONFIG_DATA_PORT, value);
    }
}

pub fn enumerate_pci_topology(
    root_bus: u8,
    visit: impl FnMut(PciDevice),
) -> Result<pci::EnumerationSummary, pci::Error> {
    pci::enumerate_topology(&mut PciConfigPorts, root_bus, visit)
}
