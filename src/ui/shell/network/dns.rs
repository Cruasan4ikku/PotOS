use super::common::{wait_for_neighbor, write_ipv4};
use crate::{arch, serial};

pub(in crate::shell) fn resolve_dns_name(name: &str) {
    if name.is_empty() || name.len() > os_kernel::network::DNS_MAX_NAME_LENGTH {
        serial::write_str("Network: invalid DNS name\r\n");
        return;
    }
    let (start, mut sent) =
        match crate::network_runtime::dns_resolve_start(name, crate::scheduler::cpu_ticks()[0]) {
            Ok(result) => result,
            Err(error) => {
                crate::report_network_runtime_error(error);
                return;
            }
        };
    match sent {
        crate::network_runtime::UdpSendResult::Sent => {}
        crate::network_runtime::UdpSendResult::NeighborResolutionPending { next_hop } => {
            let deadline = crate::scheduler::cpu_ticks()[0].saturating_add(300);
            match wait_for_neighbor(next_hop, deadline) {
                Ok(None) => {
                    let _ = crate::network_runtime::dns_resolve_close(start.handle);
                    serial::write_str("Network: DNS next-hop resolution timed out\r\n");
                    return;
                }
                Ok(Some(_)) => {
                    sent = crate::network_runtime::dns_resolve_retry(
                        start.handle,
                        start.transaction_id,
                        name,
                        crate::scheduler::cpu_ticks()[0],
                    )
                    .unwrap_or(
                        crate::network_runtime::UdpSendResult::NeighborResolutionPending {
                            next_hop,
                        },
                    );
                }
                Err(error) => {
                    let _ = crate::network_runtime::dns_resolve_close(start.handle);
                    crate::report_network_runtime_error(error);
                    return;
                }
            }
        }
    }
    let _ = sent;

    let deadline = crate::scheduler::cpu_ticks()[0].saturating_add(300);
    loop {
        match crate::network_runtime::dns_resolve_poll(start.handle, start.transaction_id, name) {
            Ok(Some(address)) => {
                let _ = crate::network_runtime::dns_resolve_close(start.handle);
                serial::write_str("Network: DNS ");
                serial::write_str(name);
                serial::write_str(" resolved to ");
                write_ipv4(address);
                serial::write_str("\r\n");
                return;
            }
            Ok(None) => {}
            Err(error) => {
                let _ = crate::network_runtime::dns_resolve_close(start.handle);
                crate::report_network_runtime_error(error);
                return;
            }
        }
        if crate::scheduler::cpu_ticks()[0] >= deadline {
            let _ = crate::network_runtime::dns_resolve_close(start.handle);
            serial::write_str("Network: DNS resolution timed out\r\n");
            return;
        }
        crate::scheduler::yield_now();
        arch::x86_64::wait_for_interrupt();
    }
}
