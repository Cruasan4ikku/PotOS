use super::*;

pub fn virtio_pci_capabilities(
    access: &mut impl ConfigAccess,
    address: DeviceAddress,
) -> Result<VirtioPciCapabilities, Error> {
    const PCI_STATUS_CAPABILITIES: u32 = 1 << 20;
    const VENDOR_CAPABILITY_ID: u8 = 0x09;
    const MAX_CAPABILITY_STEPS: usize = 48;

    if access.read_config_u32(address, 0x04) & PCI_STATUS_CAPABILITIES == 0 {
        return Err(Error::MissingVirtioCapability);
    }

    let mut pointer = access.read_config_u32(address, 0x34) as u8;
    let mut common = None;
    let mut notify = None;
    let mut isr = None;
    let mut device = None;
    let mut notify_multiplier = None;
    let mut visited_capabilities = 0u64;
    let mut steps = 0;
    while pointer != 0 && steps < MAX_CAPABILITY_STEPS {
        if !(0x40..=0xFC).contains(&pointer) || pointer & 0x03 != 0 {
            return Err(Error::InvalidCapabilityChain);
        }
        let visited_bit = 1u64 << (pointer / 4);
        if visited_capabilities & visited_bit != 0 {
            return Err(Error::InvalidCapabilityChain);
        }
        visited_capabilities |= visited_bit;
        let header = access.read_config_u32(address, pointer);
        let capability_id = header as u8;
        let next = (header >> 8) as u8;
        let capability_length = (header >> 16) as u8;
        let configuration_type = (header >> 24) as u8;

        if capability_id == VENDOR_CAPABILITY_ID && (1..=4).contains(&configuration_type) {
            let required_length = if configuration_type == 2 { 20 } else { 16 };
            if capability_length < required_length
                || usize::from(pointer) + usize::from(required_length) > 256
            {
                return Err(Error::InvalidVirtioCapability);
            }
            let bar = access.read_config_u32(address, pointer + 4) as u8;
            let offset = access.read_config_u32(address, pointer + 8);
            let length = access.read_config_u32(address, pointer + 12);
            if bar >= 6
                || length == 0
                || length > 16 * 1024 * 1024
                || offset.checked_add(length).is_none()
            {
                return Err(Error::InvalidVirtioCapability);
            }
            let region = VirtioPciRegion {
                bar,
                offset,
                length,
            };
            match configuration_type {
                1 if length >= 56 && common.replace(region).is_none() => {}
                2 if length >= 2 && notify.replace(region).is_none() => {
                    let multiplier = access.read_config_u32(address, pointer + 16);
                    if multiplier == 0 || notify_multiplier.replace(multiplier).is_some() {
                        return Err(Error::InvalidVirtioCapability);
                    }
                }
                3 if length >= 1 && isr.replace(region).is_none() => {}
                4 if length >= 8 && device.replace(region).is_none() => {}
                _ => return Err(Error::InvalidVirtioCapability),
            }
        }

        pointer = next;
        steps += 1;
    }
    if pointer != 0 {
        return Err(Error::InvalidCapabilityChain);
    }

    Ok(VirtioPciCapabilities {
        common: common.ok_or(Error::MissingVirtioCapability)?,
        notify: notify.ok_or(Error::MissingVirtioCapability)?,
        isr: isr.ok_or(Error::MissingVirtioCapability)?,
        device: device.ok_or(Error::MissingVirtioCapability)?,
        notify_multiplier: notify_multiplier.ok_or(Error::MissingVirtioCapability)?,
    })
}
