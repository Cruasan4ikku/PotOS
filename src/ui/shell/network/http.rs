use super::common::{format_ipv4, parse_ipv4_address};
use crate::{arch, serial};

pub(in crate::shell) fn http_get(arguments: &str) {
    let mut fields = arguments.split_ascii_whitespace();
    let (Some(address_text), path) = (fields.next(), fields.next()) else {
        serial::write_str("Usage: net http IPv4 [PATH]\r\n");
        return;
    };
    if fields.next().is_some() {
        serial::write_str("Usage: net http IPv4 [PATH]\r\n");
        return;
    }
    let Some(address) = parse_ipv4_address(address_text) else {
        serial::write_str("Network: invalid IPv4 HTTP address\r\n");
        return;
    };
    let path = path.unwrap_or("/");
    if path.is_empty() || path.as_bytes().first() != Some(&b'/') || path.len() > 256 {
        serial::write_str("Network: invalid HTTP path\r\n");
        return;
    }

    let handle = match crate::network_runtime::tcp_socket_open(0) {
        Ok(handle) => handle,
        Err(error) => {
            crate::report_network_runtime_error(error);
            return;
        }
    };

    let mut connected = false;
    let deadline = crate::scheduler::cpu_ticks()[0].saturating_add(300);
    while crate::scheduler::cpu_ticks()[0] < deadline {
        match crate::network_runtime::tcp_socket_connect(
            0,
            handle,
            address,
            80,
            crate::scheduler::cpu_ticks()[0],
        ) {
            Ok(crate::network_runtime::TcpConnectResult::Connected) => {
                connected = true;
                break;
            }
            Ok(crate::network_runtime::TcpConnectResult::Pending) => {}
            Err(error) => {
                let _ = crate::network_runtime::tcp_socket_close(
                    0,
                    handle,
                    crate::scheduler::cpu_ticks()[0],
                );
                crate::report_network_runtime_error(error);
                return;
            }
        }
        crate::scheduler::yield_now();
        arch::x86_64::wait_for_interrupt();
    }
    if !connected {
        let _ =
            crate::network_runtime::tcp_socket_close(0, handle, crate::scheduler::cpu_ticks()[0]);
        serial::write_str("Network: HTTP TCP connection timed out\r\n");
        return;
    }

    let mut request = [0; 512];
    let mut length = 0usize;
    length += b"GET ".len();
    request[..length].copy_from_slice(b"GET ");
    request[length..length + path.len()].copy_from_slice(path.as_bytes());
    length += path.len();
    let tail = b" HTTP/1.1\r\nHost: ";
    request[length..length + tail.len()].copy_from_slice(tail);
    length += tail.len();
    let mut host = [0u8; 15];
    let host_length = format_ipv4(address, &mut host);
    request[length..length + host_length].copy_from_slice(&host[..host_length]);
    length += host_length;
    let final_tail = b"\r\nConnection: close\r\n\r\n";
    request[length..length + final_tail.len()].copy_from_slice(final_tail);
    length += final_tail.len();

    match crate::network_runtime::tcp_socket_send(
        0,
        handle,
        &request[..length],
        crate::scheduler::cpu_ticks()[0],
    ) {
        Ok(_) => {}
        Err(error) => {
            let _ = crate::network_runtime::tcp_socket_close(
                0,
                handle,
                crate::scheduler::cpu_ticks()[0],
            );
            crate::report_network_runtime_error(error);
            return;
        }
    }

    let mut response = [0; os_kernel::network::HTTP_MAX_RESPONSE_LENGTH];
    let mut response_length = 0usize;
    let receive_deadline = crate::scheduler::cpu_ticks()[0].saturating_add(300);
    loop {
        match crate::network_runtime::tcp_socket_receive(0, handle) {
            Ok(Some(message)) => {
                let payload = message.payload();
                if response_length + payload.len() <= response.len() {
                    response[response_length..response_length + payload.len()]
                        .copy_from_slice(payload);
                    response_length += payload.len();
                } else {
                    let _ = crate::network_runtime::tcp_socket_close(
                        0,
                        handle,
                        crate::scheduler::cpu_ticks()[0],
                    );
                    serial::write_str("Network: HTTP response exceeds 4096 bytes\r\n");
                    return;
                }
            }
            Ok(None) => {}
            Err(error) => {
                let _ = crate::network_runtime::tcp_socket_close(
                    0,
                    handle,
                    crate::scheduler::cpu_ticks()[0],
                );
                crate::report_network_runtime_error(error);
                return;
            }
        }
        if let Ok(http) = os_kernel::network::parse_http_response(&response[..response_length]) {
            serial::write_str("Network: HTTP status ");
            serial::write_decimal(u64::from(http.status));
            serial::write_str(" body=");
            serial::write_bytes(http.body);
            serial::write_str("\r\n");
            let _ = crate::network_runtime::tcp_socket_close(
                0,
                handle,
                crate::scheduler::cpu_ticks()[0],
            );
            return;
        }
        if crate::scheduler::cpu_ticks()[0] >= receive_deadline {
            let _ = crate::network_runtime::tcp_socket_close(
                0,
                handle,
                crate::scheduler::cpu_ticks()[0],
            );
            serial::write_str("Network: HTTP response timed out\r\n");
            return;
        }
        crate::scheduler::yield_now();
        arch::x86_64::wait_for_interrupt();
    }
}
