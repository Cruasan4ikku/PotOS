use os_kernel::memory;

use crate::platform::{
    discover_acpi, initialize_display, initialize_mouse, report_apic_error, report_virtio_net_error,
};
use crate::{
    arch, audio_service, framebuffer, fs_service, halt, hda, mouse, network_runtime,
    report_fat16_error, report_hda_error, report_virtio_blk_error, serial, virtio_blk, virtio_net,
};

pub(super) struct InitializedDevices {
    pub(super) display: Option<framebuffer::Console<'static>>,
    pub(super) mouse: Option<mouse::Mouse>,
    pub(super) interrupt_controller: arch::x86_64::InterruptController,
}

pub(super) fn initialize(hhdm_offset: u64) -> InitializedDevices {
    let madt = discover_acpi(hhdm_offset);
    match hda::initialize(hhdm_offset) {
        Ok(Some(info)) => {
            serial::write_str("Audio: Intel HDA controller reset; output streams=");
            serial::write_decimal(u64::from(info.output_streams));
            serial::write_str(" codec mask=");
            serial::write_hex(u64::from(info.codec_mask));
            let audio_available = if let Some(codec) = info.codec {
                serial::write_str(" codec vendor=");
                serial::write_hex(u64::from(codec.vendor_id));
                serial::write_str(" output pin=");
                serial::write_decimal(u64::from(codec.output_pin));
                serial::write_str(" dac=");
                serial::write_decimal(u64::from(codec.output_converter));
                serial::write_str(" route nodes=");
                serial::write_decimal(u64::from(codec.route_nodes));
                if codec.playback_ring_started {
                    serial::write_str(" PCM ring started");
                }
                codec.playback_ring_started
            } else {
                false
            };
            audio_service::set_device_available(audio_available);
            serial::write_str("\r\n");
        }
        Ok(None) => {
            audio_service::set_device_available(false);
            serial::write_str("Audio: no Intel HDA controller found\r\n");
        }
        Err(error) => {
            audio_service::set_device_available(false);
            report_hda_error(error);
        }
    }
    let block_device = match virtio_blk::initialize(hhdm_offset) {
        Ok(Some(mut device)) => {
            serial::write_str("VirtIO block: capacity=");
            serial::write_decimal(device.capacity_sectors());
            serial::write_str(" sectors");
            if device.read_only() {
                serial::write_str(" read-only");
            }
            serial::write_str("\r\n");
            let mut first_sector = [0; 512];
            if let Err(error) = device.read_sector(0, &mut first_sector) {
                report_virtio_blk_error(error);
                halt();
            }
            serial::write_str("VirtIO block: sector 0 read passed\r\n");
            #[cfg(feature = "qemu-virtio-blk-test")]
            match device.self_test() {
                Ok(()) => {
                    serial::write_str("VirtIO block: sector read/write round-trip passed\r\n")
                }
                Err(error) => {
                    report_virtio_blk_error(error);
                    halt();
                }
            };
            Some(device)
        }
        Ok(None) => {
            serial::write_str("VirtIO block: no registered device found\r\n");
            None
        }
        Err(error) => {
            report_virtio_blk_error(error);
            halt();
        }
    };
    let network_device = match virtio_net::initialize(hhdm_offset) {
        Ok(Some(device)) => {
            let mac = device.mac_address();
            serial::write_str("VirtIO net: MAC=");
            for (index, byte) in mac.iter().enumerate() {
                if index != 0 {
                    serial::write_str(":");
                }
                serial::write_hex(u64::from(*byte));
            }
            serial::write_str(" RX/TX queues ready\r\n");
            #[cfg(feature = "qemu-virtio-net-test")]
            let mut device = device;
            #[cfg(feature = "qemu-virtio-net-test")]
            serial::write_str("VirtIO net: starting frame loopback\r\n");
            #[cfg(feature = "qemu-virtio-net-test")]
            match device.self_test() {
                Ok(()) => serial::write_str("VirtIO net: frame loopback passed\r\n"),
                Err(error) => {
                    report_virtio_net_error(error);
                    halt();
                }
            };
            Some(device)
        }
        Ok(None) => {
            serial::write_str("VirtIO net: no registered device found\r\n");
            #[cfg(feature = "qemu-virtio-net-test")]
            halt();
            #[cfg(not(feature = "qemu-virtio-net-test"))]
            None
        }
        Err(error) => {
            report_virtio_net_error(error);
            #[cfg(feature = "qemu-virtio-net-test")]
            halt();
            #[cfg(not(feature = "qemu-virtio-net-test"))]
            None
        }
    };
    let network_config =
        match os_kernel::network::Ipv4Config::new([10, 0, 2, 15], 24, [10, 0, 2, 2]) {
            Ok(config) => config,
            Err(_) => {
                serial::write_str("Network: invalid static IPv4 configuration\r\n");
                halt();
            }
        };
    let network_service = os_kernel::network::NetworkService::new(network_config);
    if network_device.is_some() {
        serial::write_str("Network: static IPv4=10.0.2.15/24 gateway=10.0.2.2\r\n");
    }
    if network_runtime::initialize(network_device, network_service).is_err() {
        serial::write_str("Network: failed to initialize shared runtime\r\n");
        halt();
    }
    match fs_service::initialize(block_device) {
        Ok(fs_service::MountState::Mounted { reclaimed_clusters }) => {
            serial::write_str("Filesystem: FAT16 mounted\r\n");
            if reclaimed_clusters != 0 {
                serial::write_str("Filesystem: reclaimed orphan clusters=");
                serial::write_decimal(u64::from(reclaimed_clusters));
                serial::write_str("\r\n");
            }
        }
        Ok(fs_service::MountState::Unformatted) => {
            serial::write_str("Filesystem: unformatted; use `format yes` to initialize\r\n");
        }
        Ok(fs_service::MountState::NoDevice) => {}
        Err(error) => report_fat16_error(error),
    }
    let display = initialize_display();
    let mouse = initialize_mouse(display.is_some());
    let interrupt_controller = memory::with_global_allocator(|allocator| {
        arch::x86_64::initialize_interrupts(mouse.is_some(), madt.as_ref(), allocator, hhdm_offset)
    });
    let interrupt_controller = match interrupt_controller {
        Ok(controller) => controller,
        Err(_) => {
            serial::write_str("Interrupts: global frame allocator is unavailable\r\n");
            halt();
        }
    };
    serial::write_str("Serial: COM1 receive IRQ enabled\r\n");
    match interrupt_controller {
        arch::x86_64::InterruptController::Apic { x2apic: true } => {
            serial::write_str("Interrupts: x2APIC/IOAPIC active, PIT at 100 Hz\r\n");
        }
        arch::x86_64::InterruptController::Apic { x2apic: false } => {
            serial::write_str("Interrupts: xAPIC/IOAPIC active, PIT at 100 Hz\r\n");
        }
        arch::x86_64::InterruptController::Pic => {
            serial::write_str("Interrupts: PIC active, PIT at 100 Hz\r\n");
        }
        arch::x86_64::InterruptController::PicFallback(error) => {
            report_apic_error(error);
            serial::write_str("Interrupts: PIC fallback active, PIT at 100 Hz\r\n");
        }
    }

    InitializedDevices {
        display,
        mouse,
        interrupt_controller,
    }
}
