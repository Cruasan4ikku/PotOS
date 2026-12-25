#[path = "pci/enumeration.rs"]
mod enumeration;
#[path = "pci/virtio.rs"]
mod virtio;

pub use enumeration::{enumerate_bus, enumerate_topology};
pub use virtio::virtio_pci_capabilities;

const DEVICE_COUNT: usize = 32;
const FUNCTION_COUNT: usize = 8;
const VENDOR_ID_ABSENT: u16 = u16::MAX;

pub const MAX_FUNCTIONS_PER_BUS: usize = DEVICE_COUNT * FUNCTION_COUNT;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DeviceAddress {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciDevice {
    pub address: DeviceAddress,
    pub vendor_id: u16,
    pub device_id: u16,
    pub class_code: u8,
    pub subclass: u8,
    pub programming_interface: u8,
    pub header_type: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciDeviceId {
    pub vendor_id: u16,
    pub device_id: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciDriverRegistration {
    pub name: &'static str,
    pub device_ids: &'static [PciDeviceId],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VirtioPciRegion {
    pub bar: u8,
    pub offset: u32,
    pub length: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VirtioPciCapabilities {
    pub common: VirtioPciRegion,
    pub notify: VirtioPciRegion,
    pub isr: VirtioPciRegion,
    pub device: VirtioPciRegion,
    pub notify_multiplier: u32,
}

const VIRTIO_BLOCK_DEVICE_IDS: [PciDeviceId; 2] = [
    PciDeviceId {
        vendor_id: 0x1AF4,
        device_id: 0x1001,
    },
    PciDeviceId {
        vendor_id: 0x1AF4,
        device_id: 0x1042,
    },
];

const VIRTIO_NET_DEVICE_IDS: [PciDeviceId; 2] = [
    PciDeviceId {
        vendor_id: 0x1AF4,
        device_id: 0x1000,
    },
    PciDeviceId {
        vendor_id: 0x1AF4,
        device_id: 0x1041,
    },
];

pub const PCI_DRIVER_REGISTRATIONS: &[PciDriverRegistration] = &[
    PciDriverRegistration {
        name: "virtio-blk",
        device_ids: &VIRTIO_BLOCK_DEVICE_IDS,
    },
    PciDriverRegistration {
        name: "virtio-net",
        device_ids: &VIRTIO_NET_DEVICE_IDS,
    },
];

impl PciDevice {
    pub const EMPTY: Self = Self {
        address: DeviceAddress {
            bus: 0,
            device: 0,
            function: 0,
        },
        vendor_id: 0,
        device_id: 0,
        class_code: 0,
        subclass: 0,
        programming_interface: 0,
        header_type: 0,
    };
}

pub fn driver_for(device: &PciDevice) -> Option<&'static PciDriverRegistration> {
    PCI_DRIVER_REGISTRATIONS.iter().find(|registration| {
        registration
            .device_ids
            .iter()
            .any(|id| id.vendor_id == device.vendor_id && id.device_id == device.device_id)
    })
}

pub fn is_hda_controller(device: &PciDevice) -> bool {
    device.class_code == 0x04 && device.subclass == 0x03
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    OutputBufferTooSmall,
    InvalidCapabilityChain,
    InvalidVirtioCapability,
    MissingVirtioCapability,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EnumerationSummary {
    pub buses_scanned: usize,
    pub devices_found: usize,
}

pub trait ConfigAccess {
    fn read_config_u32(&mut self, address: DeviceAddress, offset: u8) -> u32;
}

#[cfg(test)]
mod tests {
    use std::vec;
    use std::vec::Vec;

    use super::{
        ConfigAccess, DeviceAddress, EnumerationSummary, Error, PciDevice, VirtioPciRegion,
        driver_for, enumerate_bus, enumerate_topology, is_hda_controller, virtio_pci_capabilities,
    };

    struct MockConfig {
        functions: Vec<(u8, u8, u8, [u32; 7])>,
    }

    impl ConfigAccess for MockConfig {
        fn read_config_u32(&mut self, address: DeviceAddress, offset: u8) -> u32 {
            self.functions
                .iter()
                .find(|(bus, device, function, _)| {
                    *bus == address.bus
                        && *device == address.device
                        && *function == address.function
                })
                .map_or(u32::MAX, |(_, _, _, registers)| {
                    registers[usize::from(offset / 4)]
                })
        }
    }

    struct MockCapabilityConfig {
        registers: [u32; 64],
    }

    impl ConfigAccess for MockCapabilityConfig {
        fn read_config_u32(&mut self, _address: DeviceAddress, offset: u8) -> u32 {
            self.registers[usize::from(offset) / 4]
        }
    }

    fn set_config_byte(registers: &mut [u32; 64], offset: usize, value: u8) {
        let shift = (offset % 4) * 8;
        let register = &mut registers[offset / 4];
        *register = (*register & !(0xFF << shift)) | (u32::from(value) << shift);
    }

    #[test]
    fn identifies_high_definition_audio_by_pci_class() {
        let mut device = PciDevice {
            class_code: 0x04,
            subclass: 0x03,
            ..PciDevice::EMPTY
        };
        assert!(is_hda_controller(&device));

        device.subclass = 0x01;
        assert!(!is_hda_controller(&device));
        device.subclass = 0x03;
        device.class_code = 0x01;
        assert!(!is_hda_controller(&device));
    }

    fn configure_virtio_capability(
        config: &mut MockCapabilityConfig,
        pointer: u8,
        next: u8,
        capability_length: u8,
        configuration_type: u8,
        bar: u8,
        offset: u32,
        length: u32,
    ) {
        config.registers[usize::from(pointer) / 4] = 0x09
            | (u32::from(next) << 8)
            | (u32::from(capability_length) << 16)
            | (u32::from(configuration_type) << 24);
        config.registers[(usize::from(pointer) + 4) / 4] = u32::from(bar);
        config.registers[(usize::from(pointer) + 8) / 4] = offset;
        config.registers[(usize::from(pointer) + 12) / 4] = length;
    }

    fn mock_virtio_capabilities() -> MockCapabilityConfig {
        let mut config = MockCapabilityConfig { registers: [0; 64] };
        config.registers[1] = 1 << 20;
        set_config_byte(&mut config.registers, 0x34, 0x40);
        configure_virtio_capability(&mut config, 0x40, 0x50, 16, 1, 0, 0x100, 56);
        configure_virtio_capability(&mut config, 0x50, 0x64, 20, 2, 0, 0x1000, 0x1000);
        config.registers[(0x50 + 16) / 4] = 4;
        configure_virtio_capability(&mut config, 0x64, 0x74, 16, 3, 0, 0x2000, 1);
        configure_virtio_capability(&mut config, 0x74, 0, 16, 4, 2, 0x100, 8);
        config
    }

    fn function(
        bus: u8,
        device: u8,
        function: u8,
        vendor_id: u16,
        device_id: u16,
        class_info: u32,
        header_type: u8,
    ) -> (u8, u8, u8, [u32; 7]) {
        let mut registers = [0; 7];
        registers[0] = (u32::from(device_id) << 16) | u32::from(vendor_id);
        registers[2] = class_info;
        registers[3] = u32::from(header_type) << 16;
        (bus, device, function, registers)
    }

    #[test]
    fn enumerates_present_devices_and_decodes_classes() {
        let mut config = MockConfig {
            functions: vec![function(0, 2, 0, 0x1234, 0x5678, 0x0C03_3001, 0)],
        };
        let mut devices = [PciDevice::EMPTY; 1];

        let count = enumerate_bus(&mut config, 0, &mut devices).unwrap();

        assert_eq!(count, 1);
        assert_eq!(devices[0].address.device, 2);
        assert_eq!(devices[0].vendor_id, 0x1234);
        assert_eq!(devices[0].device_id, 0x5678);
        assert_eq!(devices[0].class_code, 0x0C);
        assert_eq!(devices[0].subclass, 0x03);
        assert_eq!(devices[0].programming_interface, 0x30);
    }

    #[test]
    fn enumerates_extra_functions_only_for_multifunction_devices() {
        let mut config = MockConfig {
            functions: vec![
                function(0, 1, 0, 0x1111, 0x0001, 0x0106_0100, 0x80),
                function(0, 1, 3, 0x1111, 0x0002, 0x0200_0000, 0),
                function(0, 4, 0, 0x2222, 0x0001, 0x0300_0000, 0),
                function(0, 4, 1, 0x2222, 0x0002, 0x0400_0000, 0),
            ],
        };
        let mut devices = [PciDevice::EMPTY; 4];

        let count = enumerate_bus(&mut config, 0, &mut devices).unwrap();

        assert_eq!(count, 3);
        assert_eq!(
            devices[..count]
                .iter()
                .map(|device| (device.address.device, device.address.function))
                .collect::<Vec<_>>(),
            [(1, 0), (1, 3), (4, 0)]
        );
        assert_eq!(devices[0].header_type, 0);
    }

    #[test]
    fn reports_output_capacity_exhaustion() {
        let mut config = MockConfig {
            functions: vec![
                function(0, 0, 0, 0x1234, 0x0001, 0, 0),
                function(0, 1, 0, 0x1234, 0x0002, 0, 0),
            ],
        };
        let mut devices = [PciDevice::EMPTY; 1];

        assert_eq!(
            enumerate_bus(&mut config, 0, &mut devices),
            Err(Error::OutputBufferTooSmall)
        );
    }

    #[test]
    fn matches_virtio_block_ids_without_misclassifying_network_devices() {
        let mut device = PciDevice {
            address: DeviceAddress::default(),
            vendor_id: 0x1AF4,
            device_id: 0x1042,
            class_code: 0,
            subclass: 0,
            programming_interface: 0,
            header_type: 0,
        };
        assert_eq!(
            driver_for(&device).map(|driver| driver.name),
            Some("virtio-blk")
        );

        device.device_id = 0x1001;
        assert_eq!(
            driver_for(&device).map(|driver| driver.name),
            Some("virtio-blk")
        );

        device.device_id = 0x1041;
        assert_eq!(
            driver_for(&device).map(|driver| driver.name),
            Some("virtio-net")
        );
        device.device_id = 0x1000;
        assert_eq!(
            driver_for(&device).map(|driver| driver.name),
            Some("virtio-net")
        );
        device.vendor_id = 0x1234;
        device.device_id = 0x1042;
        assert_eq!(driver_for(&device), None);
    }

    #[test]
    fn matches_transitional_and_modern_virtio_network_ids() {
        let mut device = PciDevice {
            address: DeviceAddress::default(),
            vendor_id: 0x1AF4,
            device_id: 0x1000,
            class_code: 0,
            subclass: 0,
            programming_interface: 0,
            header_type: 0,
        };
        assert_eq!(
            driver_for(&device).map(|driver| driver.name),
            Some("virtio-net")
        );

        device.device_id = 0x1041;
        assert_eq!(
            driver_for(&device).map(|driver| driver.name),
            Some("virtio-net")
        );

        device.device_id = 0x1042;
        assert_eq!(
            driver_for(&device).map(|driver| driver.name),
            Some("virtio-blk")
        );
    }

    #[test]
    fn parses_virtio_pci_capabilities_and_notify_multiplier() {
        let mut config = mock_virtio_capabilities();
        let capabilities = virtio_pci_capabilities(&mut config, DeviceAddress::default()).unwrap();

        assert_eq!(
            capabilities.common,
            VirtioPciRegion {
                bar: 0,
                offset: 0x100,
                length: 56,
            }
        );
        assert_eq!(capabilities.notify.bar, 0);
        assert_eq!(capabilities.notify.offset, 0x1000);
        assert_eq!(capabilities.notify.length, 0x1000);
        assert_eq!(capabilities.isr.offset, 0x2000);
        assert_eq!(capabilities.device.bar, 2);
        assert_eq!(capabilities.notify_multiplier, 4);
    }

    #[test]
    fn rejects_cyclic_virtio_capability_chains() {
        let mut config = mock_virtio_capabilities();
        set_config_byte(&mut config.registers, 0x41, 0x40);

        assert_eq!(
            virtio_pci_capabilities(&mut config, DeviceAddress::default()),
            Err(Error::InvalidCapabilityChain)
        );
    }

    #[test]
    fn traverses_bridges_once_and_ignores_invalid_bus_ranges() {
        let mut config = MockConfig {
            functions: vec![
                function(0, 1, 0, 0x1111, 0x0001, 0x0604_0000, 1),
                function(0, 2, 0, 0x1111, 0x0002, 0x0604_0000, 1),
                function(2, 1, 0, 0x2222, 0x0001, 0x0106_0100, 0),
                function(2, 2, 0, 0x2222, 0x0002, 0x0604_0000, 1),
                function(5, 1, 0, 0x3333, 0x0001, 0x0300_0000, 0),
                function(5, 2, 0, 0x3333, 0x0002, 0x0604_0000, 1),
                function(3, 1, 0, 0x4444, 0x0001, 0x0400_0000, 0),
            ],
        };
        config.functions[0].3[6] = 0x0002_0200;
        config.functions[1].3[6] = 0x0003_0909;
        config.functions[3].3[6] = 0x0005_0502;
        config.functions[5].3[6] = 0x0005_0205;
        let mut found = Vec::new();

        let summary = enumerate_topology(&mut config, 0, |device| {
            found.push((device.address.bus, device.address.device));
        })
        .unwrap();

        assert_eq!(
            summary,
            EnumerationSummary {
                buses_scanned: 3,
                devices_found: 6,
            }
        );
        assert_eq!(found, [(0, 1), (0, 2), (2, 1), (2, 2), (5, 1), (5, 2)]);
    }
}
