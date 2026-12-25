use super::common::{parse_ipv4_address, report_resolved_neighbor, wait_for_neighbor, write_ipv4};
use crate::serial;

pub(in crate::shell) fn print_network_status() {
    let status = match crate::network_runtime::status(crate::scheduler::cpu_ticks()[0]) {
        Ok(status) => status,
        Err(error) => {
            crate::report_network_runtime_error(error);
            return;
        }
    };
    serial::write_str("Network: ");
    serial::write_str(if status.online {
        "VirtIO-net background service active"
    } else {
        "VirtIO-net unavailable"
    });
    serial::write_str("\r\n  IPv4: ");
    write_ipv4(status.config.address());
    serial::write_byte(b'/');
    serial::write_decimal(u64::from(status.config.prefix_length()));
    serial::write_str("  gateway: ");
    write_ipv4(status.config.gateway());
    serial::write_str("\r\n  ARP entries: ");
    serial::write_decimal(status.arp_entries as u64);
    serial::write_str("  dropped frames: ");
    serial::write_decimal(status.dropped_frames);
    serial::write_str("\r\n");
}

pub(in crate::shell) fn configure_network(arguments: &str) {
    let mut fields = arguments.split_ascii_whitespace();
    let Some(address_and_prefix) = fields.next() else {
        serial::write_str("Usage: net config IP/PREFIX GATEWAY\r\n");
        return;
    };
    let Some(gateway_text) = fields.next() else {
        serial::write_str("Usage: net config IP/PREFIX GATEWAY\r\n");
        return;
    };
    if fields.next().is_some() {
        serial::write_str("Usage: net config IP/PREFIX GATEWAY\r\n");
        return;
    }

    let Some((address_text, prefix_text)) = address_and_prefix.split_once('/') else {
        serial::write_str("Network: invalid static IPv4 configuration\r\n");
        return;
    };
    if prefix_text.is_empty() || !prefix_text.bytes().all(|byte| byte.is_ascii_digit()) {
        serial::write_str("Network: invalid static IPv4 configuration\r\n");
        return;
    }
    let Some(address) = parse_ipv4_address(address_text) else {
        serial::write_str("Network: invalid static IPv4 configuration\r\n");
        return;
    };
    let Some(gateway) = parse_ipv4_address(gateway_text) else {
        serial::write_str("Network: invalid static IPv4 configuration\r\n");
        return;
    };
    let Ok(prefix_length) = prefix_text.parse::<u8>() else {
        serial::write_str("Network: invalid static IPv4 configuration\r\n");
        return;
    };
    let config = match os_kernel::network::Ipv4Config::new(address, prefix_length, gateway) {
        Ok(config) => config,
        Err(_) => {
            serial::write_str("Network: invalid static IPv4 configuration\r\n");
            return;
        }
    };

    if let Err(error) = crate::network_runtime::set_config(config) {
        crate::report_network_runtime_error(error);
        return;
    }
    serial::write_str("Network: static IPv4 updated to ");
    write_ipv4(config.address());
    serial::write_byte(b'/');
    serial::write_decimal(u64::from(config.prefix_length()));
    serial::write_str(" gateway ");
    write_ipv4(config.gateway());
    serial::write_str("; ARP cache cleared\r\n");
}

pub(in crate::shell) fn resolve_network_address(destination_text: &str) {
    let Some(destination) = parse_ipv4_address(destination_text) else {
        serial::write_str("Network: invalid IPv4 destination\r\n");
        return;
    };
    let (next_hop, cached_mac) = match crate::network_runtime::resolve_next_hop(
        destination,
        crate::scheduler::cpu_ticks()[0],
    ) {
        Ok(resolution) => resolution,
        Err(crate::network_runtime::Error::Packet) => {
            serial::write_str("Network: destination is not a valid IPv4 host\r\n");
            return;
        }
        Err(error) => {
            crate::report_network_runtime_error(error);
            return;
        }
    };
    if let Some(mac) = cached_mac {
        report_resolved_neighbor(destination, next_hop, mac);
        return;
    }

    serial::write_str("Network: resolving ");
    write_ipv4(destination);
    serial::write_str(" via ");
    write_ipv4(next_hop);
    serial::write_str("\r\n");
    let deadline = crate::scheduler::cpu_ticks()[0].saturating_add(300);
    match wait_for_neighbor(next_hop, deadline) {
        Ok(Some(mac)) => report_resolved_neighbor(destination, next_hop, mac),
        Ok(None) => serial::write_str("Network: ARP resolution timed out\r\n"),
        Err(error) => crate::report_network_runtime_error(error),
    }
}
