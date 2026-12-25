use super::common::{parse_ipv4_address, wait_for_neighbor, write_ipv4};
use crate::{arch, serial};

pub(in crate::shell) fn listen_udp_endpoint(port_text: &str) {
    if port_text.is_empty() || !port_text.bytes().all(|byte| byte.is_ascii_digit()) {
        serial::write_str("Usage: net udp listen PORT\r\n");
        return;
    }
    let Ok(port) = port_text.parse::<u16>() else {
        serial::write_str("Network: invalid UDP port\r\n");
        return;
    };
    let handle = match crate::network_runtime::udp_bind(port) {
        Ok(handle) => handle,
        Err(error) => {
            crate::report_network_runtime_error(error);
            return;
        }
    };

    serial::write_str("Network: UDP endpoint listening on ");
    serial::write_decimal(u64::from(port));
    serial::write_str("\r\n");
    let received = wait_for_udp_datagram(handle);
    if let Err(error) = crate::network_runtime::udp_close(handle) {
        crate::report_network_runtime_error(error);
    }
    match received {
        Ok(Some(datagram)) => {
            serial::write_str("Network: UDP received from ");
            write_ipv4(datagram.source_ip);
            serial::write_byte(b':');
            serial::write_decimal(u64::from(datagram.source_port));
            serial::write_str(" payload=");
            const HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";
            for byte in datagram.payload() {
                serial::write_byte(HEX_DIGITS[usize::from(*byte >> 4)]);
                serial::write_byte(HEX_DIGITS[usize::from(*byte & 0x0F)]);
            }
            serial::write_str("\r\n");
        }
        Ok(None) => serial::write_str("Network: UDP receive timed out\r\n"),
        Err(error) => crate::report_network_runtime_error(error),
    }
}

fn wait_for_udp_datagram(
    handle: u64,
) -> Result<Option<os_kernel::network::ReceivedUdpDatagram>, crate::network_runtime::Error> {
    let deadline = crate::scheduler::cpu_ticks()[0].saturating_add(300);
    loop {
        if let Some(datagram) = crate::network_runtime::udp_receive(handle)? {
            return Ok(Some(datagram));
        }
        if crate::scheduler::cpu_ticks()[0] >= deadline {
            return Ok(None);
        }
        crate::scheduler::yield_now();
        arch::x86_64::wait_for_interrupt();
    }
}

pub(in crate::shell) fn send_udp_datagram(arguments: &str) {
    let mut fields = arguments.split_ascii_whitespace();
    let (
        Some(source_port_text),
        Some(destination_text),
        Some(destination_port_text),
        Some(payload),
    ) = (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        serial::write_str("Usage: net udp send SOURCE_PORT IPv4 DEST_PORT PAYLOAD\r\n");
        return;
    };
    if fields.next().is_some() {
        serial::write_str("Usage: net udp send SOURCE_PORT IPv4 DEST_PORT PAYLOAD\r\n");
        return;
    }
    let Ok(source_port) = source_port_text.parse::<u16>() else {
        serial::write_str("Network: invalid UDP source port\r\n");
        return;
    };
    let Some(destination) = parse_ipv4_address(destination_text) else {
        serial::write_str("Network: invalid IPv4 destination\r\n");
        return;
    };
    let Ok(destination_port) = destination_port_text.parse::<u16>() else {
        serial::write_str("Network: invalid UDP destination port\r\n");
        return;
    };
    let handle = match crate::network_runtime::udp_bind(source_port) {
        Ok(handle) => handle,
        Err(error) => {
            crate::report_network_runtime_error(error);
            return;
        }
    };
    let result = transmit_udp_endpoint(handle, destination, destination_port, payload.as_bytes());
    if let Err(error) = crate::network_runtime::udp_close(handle) {
        crate::report_network_runtime_error(error);
    }
    match result {
        Ok(()) => {
            serial::write_str("Network: UDP datagram sent to ");
            write_ipv4(destination);
            serial::write_byte(b':');
            serial::write_decimal(u64::from(destination_port));
            serial::write_str("\r\n");
        }
        Err(UdpSendError::TimedOut) => {
            serial::write_str("Network: UDP next-hop resolution timed out\r\n");
        }
        Err(UdpSendError::Runtime(error)) => {
            crate::report_network_runtime_error(error);
        }
    }
}

enum UdpSendError {
    TimedOut,
    Runtime(crate::network_runtime::Error),
}

fn transmit_udp_endpoint(
    handle: u64,
    destination: [u8; 4],
    destination_port: u16,
    payload: &[u8],
) -> Result<(), UdpSendError> {
    match crate::network_runtime::udp_send_to(
        handle,
        destination,
        destination_port,
        payload,
        crate::scheduler::cpu_ticks()[0],
    )
    .map_err(UdpSendError::Runtime)?
    {
        crate::network_runtime::UdpSendResult::Sent => Ok(()),
        crate::network_runtime::UdpSendResult::NeighborResolutionPending { next_hop } => {
            let deadline = crate::scheduler::cpu_ticks()[0].saturating_add(300);
            if wait_for_neighbor(next_hop, deadline)
                .map_err(UdpSendError::Runtime)?
                .is_none()
            {
                return Err(UdpSendError::TimedOut);
            }
            match crate::network_runtime::udp_send_to(
                handle,
                destination,
                destination_port,
                payload,
                crate::scheduler::cpu_ticks()[0],
            )
            .map_err(UdpSendError::Runtime)?
            {
                crate::network_runtime::UdpSendResult::Sent => Ok(()),
                crate::network_runtime::UdpSendResult::NeighborResolutionPending { .. } => {
                    Err(UdpSendError::TimedOut)
                }
            }
        }
    }
}
