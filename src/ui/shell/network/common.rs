use crate::{arch, serial};

pub(super) fn format_ipv4(address: [u8; 4], output: &mut [u8; 15]) -> usize {
    let mut length = 0;
    for (index, octet) in address.iter().enumerate() {
        if index != 0 {
            output[length] = b'.';
            length += 1;
        }
        let digits = if *octet >= 100 {
            3
        } else if *octet >= 10 {
            2
        } else {
            1
        };
        let start = length;
        length += digits;
        let mut value = *octet;
        for position in (start..length).rev() {
            output[position] = b'0' + value % 10;
            value /= 10;
        }
    }
    length
}

pub(super) fn report_resolved_neighbor(destination: [u8; 4], next_hop: [u8; 4], mac: [u8; 6]) {
    serial::write_str("Network: resolved ");
    write_ipv4(destination);
    if destination != next_hop {
        serial::write_str(" via ");
        write_ipv4(next_hop);
    }
    serial::write_str(" at ");
    write_mac(mac);
    serial::write_str("\r\n");
}

pub(super) fn wait_for_neighbor(
    next_hop: [u8; 4],
    deadline: u64,
) -> Result<Option<[u8; 6]>, crate::network_runtime::Error> {
    loop {
        let now = crate::scheduler::cpu_ticks()[0];
        if now >= deadline {
            return Ok(None);
        }
        if let Some(mac) = crate::network_runtime::arp_lookup(next_hop, now)? {
            return Ok(Some(mac));
        }
        crate::scheduler::yield_now();
        arch::x86_64::wait_for_interrupt();
    }
}

pub(super) fn parse_ipv4_address(value: &str) -> Option<[u8; 4]> {
    let mut parts = value.split('.');
    let mut address = [0; 4];
    for octet in &mut address {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *octet = part.parse().ok()?;
    }
    parts.next().is_none().then_some(address)
}

pub(super) fn write_ipv4(address: [u8; 4]) {
    for (index, octet) in address.iter().enumerate() {
        if index != 0 {
            serial::write_byte(b'.');
        }
        serial::write_decimal(u64::from(*octet));
    }
}

pub(super) fn write_mac(mac: [u8; 6]) {
    const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";
    for (index, byte) in mac.iter().enumerate() {
        if index != 0 {
            serial::write_byte(b':');
        }
        serial::write_byte(HEX_DIGITS[usize::from(byte >> 4)]);
        serial::write_byte(HEX_DIGITS[usize::from(byte & 0x0F)]);
    }
}
