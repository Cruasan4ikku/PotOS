use super::*;

pub fn enumerate_bus(
    access: &mut impl ConfigAccess,
    bus: u8,
    output: &mut [PciDevice],
) -> Result<usize, Error> {
    let mut device_count = 0;
    for device in 0..DEVICE_COUNT {
        let address = DeviceAddress {
            bus,
            device: device as u8,
            function: 0,
        };
        let vendor_and_device = access.read_config_u32(address, 0);
        if vendor_and_device as u16 == VENDOR_ID_ABSENT {
            continue;
        }

        device_count = append_device(access, address, vendor_and_device, output, device_count)?;
        let header_type = (access.read_config_u32(address, 0x0C) >> 16) as u8;
        if header_type & 0x80 == 0 {
            continue;
        }

        for function in 1..FUNCTION_COUNT {
            let address = DeviceAddress {
                function: function as u8,
                ..address
            };
            let vendor_and_device = access.read_config_u32(address, 0);
            if vendor_and_device as u16 == VENDOR_ID_ABSENT {
                continue;
            }
            device_count = append_device(access, address, vendor_and_device, output, device_count)?;
        }
    }

    Ok(device_count)
}

pub fn enumerate_topology(
    access: &mut impl ConfigAccess,
    root_bus: u8,
    mut visit: impl FnMut(PciDevice),
) -> Result<EnumerationSummary, Error> {
    let mut pending_buses = [0u8; 256];
    let mut pending_count = 1;
    pending_buses[0] = root_bus;

    let mut visited_buses = [0u64; 4];
    mark_bus_visited(&mut visited_buses, root_bus);

    let mut devices = [PciDevice::EMPTY; MAX_FUNCTIONS_PER_BUS];
    let mut summary = EnumerationSummary::default();
    let mut next_bus = 0;
    while next_bus < pending_count {
        let bus = pending_buses[next_bus];
        next_bus += 1;
        let count = enumerate_bus(access, bus, &mut devices)?;
        summary.buses_scanned += 1;
        summary.devices_found += count;

        for device in &devices[..count] {
            visit(*device);
            if device.class_code != 0x06 || device.subclass != 0x04 || device.header_type != 0x01 {
                continue;
            }

            let bus_numbers = access.read_config_u32(device.address, 0x18);
            let primary = bus_numbers as u8;
            let secondary = (bus_numbers >> 8) as u8;
            let subordinate = (bus_numbers >> 16) as u8;
            if primary != bus || secondary == 0 || secondary > subordinate {
                continue;
            }
            if !mark_bus_visited(&mut visited_buses, secondary) {
                continue;
            }

            pending_buses[pending_count] = secondary;
            pending_count += 1;
        }
    }

    Ok(summary)
}

fn append_device(
    access: &mut impl ConfigAccess,
    address: DeviceAddress,
    vendor_and_device: u32,
    output: &mut [PciDevice],
    device_count: usize,
) -> Result<usize, Error> {
    let device_info = access.read_config_u32(address, 0x08);
    let header_type = (access.read_config_u32(address, 0x0C) >> 16) as u8 & 0x7F;
    let output_device = output
        .get_mut(device_count)
        .ok_or(Error::OutputBufferTooSmall)?;
    *output_device = PciDevice {
        address,
        vendor_id: vendor_and_device as u16,
        device_id: (vendor_and_device >> 16) as u16,
        class_code: (device_info >> 24) as u8,
        subclass: (device_info >> 16) as u8,
        programming_interface: (device_info >> 8) as u8,
        header_type,
    };
    Ok(device_count + 1)
}

fn mark_bus_visited(visited: &mut [u64; 4], bus: u8) -> bool {
    let word = usize::from(bus) / 64;
    let bit = 1u64 << (bus % 64);
    if visited[word] & bit != 0 {
        false
    } else {
        visited[word] |= bit;
        true
    }
}
