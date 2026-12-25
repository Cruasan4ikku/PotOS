use super::common::write_ipv4;
use crate::{arch, serial};

pub(in crate::shell) fn configure_network_dhcp() {
    let transaction_id = match crate::network_runtime::start_dhcp() {
        Ok(transaction_id) => transaction_id,
        Err(error) => {
            crate::report_network_runtime_error(error);
            return;
        }
    };
    serial::write_str("Network: DHCP discover sent\r\n");

    match perform_dhcp_exchange(transaction_id) {
        Ok(config) => {
            if let Err(error) = crate::network_runtime::finish_dhcp(transaction_id, config) {
                crate::network_runtime::cancel_dhcp(transaction_id);
                crate::report_network_runtime_error(error);
                return;
            }
            serial::write_str("Network: DHCP configured ");
            write_ipv4(config.address());
            serial::write_byte(b'/');
            serial::write_decimal(u64::from(config.prefix_length()));
            serial::write_str(" gateway ");
            write_ipv4(config.gateway());
            serial::write_str("; ARP cache cleared\r\n");
        }
        Err(DhcpExchangeError::Message(message)) => {
            crate::network_runtime::cancel_dhcp(transaction_id);
            serial::write_str(message);
            serial::write_str("\r\n");
        }
        Err(DhcpExchangeError::Runtime(error)) => {
            crate::network_runtime::cancel_dhcp(transaction_id);
            crate::report_network_runtime_error(error);
        }
    }
}

enum DhcpExchangeError {
    Message(&'static str),
    Runtime(crate::network_runtime::Error),
}

impl From<crate::network_runtime::Error> for DhcpExchangeError {
    fn from(error: crate::network_runtime::Error) -> Self {
        Self::Runtime(error)
    }
}

fn perform_dhcp_exchange(
    transaction_id: u32,
) -> Result<os_kernel::network::Ipv4Config, DhcpExchangeError> {
    let offer = match wait_for_dhcp_message(transaction_id)? {
        Some(message) if message.message_type == os_kernel::network::DhcpMessageType::Offer => {
            message
        }
        Some(message) if message.message_type == os_kernel::network::DhcpMessageType::Nak => {
            return Err(DhcpExchangeError::Message(
                "Network: DHCP server rejected the request",
            ));
        }
        Some(_) => {
            return Err(DhcpExchangeError::Message(
                "Network: unexpected DHCP response; configuration unchanged",
            ));
        }
        None => return Err(DhcpExchangeError::Message("Network: DHCP offer timed out")),
    };
    let server_identifier = offer.server_identifier.ok_or(DhcpExchangeError::Message(
        "Network: DHCP offer has no server identifier",
    ))?;
    if offer.configuration().is_err() {
        return Err(DhcpExchangeError::Message(
            "Network: DHCP offer has invalid IPv4 settings",
        ));
    }
    crate::network_runtime::send_dhcp_request(
        transaction_id,
        offer.offered_address,
        server_identifier,
    )
    .map_err(DhcpExchangeError::Runtime)?;

    let acknowledgement = match wait_for_dhcp_message(transaction_id)? {
        Some(message) if message.message_type == os_kernel::network::DhcpMessageType::Ack => {
            message
        }
        Some(message) if message.message_type == os_kernel::network::DhcpMessageType::Nak => {
            return Err(DhcpExchangeError::Message(
                "Network: DHCP server rejected the request",
            ));
        }
        Some(_) => {
            return Err(DhcpExchangeError::Message(
                "Network: unexpected DHCP response; configuration unchanged",
            ));
        }
        None => {
            return Err(DhcpExchangeError::Message(
                "Network: DHCP acknowledgement timed out",
            ));
        }
    };
    if acknowledgement.offered_address != [0; 4]
        && acknowledgement.offered_address != offer.offered_address
    {
        return Err(DhcpExchangeError::Message(
            "Network: DHCP acknowledgement changed the offered address",
        ));
    }
    if acknowledgement
        .server_identifier
        .is_some_and(|server| server != server_identifier)
    {
        return Err(DhcpExchangeError::Message(
            "Network: DHCP acknowledgement came from another server",
        ));
    }
    match acknowledgement.configuration() {
        Ok(config) if config.address() == offer.offered_address => Ok(config),
        Ok(_) | Err(_) => Err(DhcpExchangeError::Message(
            "Network: DHCP acknowledgement has invalid IPv4 settings",
        )),
    }
}

fn wait_for_dhcp_message(
    transaction_id: u32,
) -> Result<Option<os_kernel::network::DhcpMessage>, DhcpExchangeError> {
    let deadline = crate::scheduler::cpu_ticks()[0].saturating_add(300);
    loop {
        match crate::network_runtime::take_dhcp_message(transaction_id) {
            Ok(Some(message)) => return Ok(Some(message)),
            Ok(None) => {}
            Err(error) => return Err(DhcpExchangeError::Runtime(error)),
        }
        if crate::scheduler::cpu_ticks()[0] >= deadline {
            return Ok(None);
        }
        crate::scheduler::yield_now();
        arch::x86_64::wait_for_interrupt();
    }
}
