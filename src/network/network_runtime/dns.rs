use super::*;

pub(crate) fn dns_resolve_start(
    name: &str,
    now: u64,
) -> Result<(DnsResolveStart, UdpSendResult), Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    if !state.online {
        return Err(Error::NotOnline);
    }
    let transaction_id = (now as u16).wrapping_add(0x5A17);
    let mut dns_query = [0; network::DNS_MAX_QUERY_LENGTH];
    let query_length = network::build_dns_query(&mut dns_query, transaction_id, name).map_err(
        |error| match error {
            network::Error::InvalidDnsName => Error::InvalidDnsName,
            _ => Error::Packet,
        },
    )?;

    let mut handle = None;
    for port in 53000u16..=53003u16 {
        match state.udp_endpoints.bind(port) {
            Ok(bound) => {
                handle = Some((bound, port));
                break;
            }
            Err(network::Error::UdpPortInUse) => {}
            Err(error) => return Err(Error::Endpoint(error)),
        }
    }
    let (handle, _port) = handle.ok_or(Error::Endpoint(network::Error::UdpEndpointTableFull))?;

    match super::sockets::send_udp_to_locked(
        &mut state,
        handle,
        [10, 0, 2, 3],
        53,
        &dns_query[..query_length],
        now,
    ) {
        Ok(send) => Ok((
            DnsResolveStart {
                handle,
                transaction_id,
            },
            send,
        )),
        Err(error) => {
            let _ = state.udp_endpoints.close(handle);
            Err(error)
        }
    }
}

pub(crate) fn dns_resolve_retry(
    handle: u64,
    transaction_id: u16,
    name: &str,
    now: u64,
) -> Result<UdpSendResult, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    let mut dns_query = [0; network::DNS_MAX_QUERY_LENGTH];
    let query_length = network::build_dns_query(&mut dns_query, transaction_id, name).map_err(
        |error| match error {
            network::Error::InvalidDnsName => Error::InvalidDnsName,
            _ => Error::Packet,
        },
    )?;
    super::sockets::send_udp_to_locked(
        &mut state,
        handle,
        [10, 0, 2, 3],
        53,
        &dns_query[..query_length],
        now,
    )
}

pub(crate) fn dns_resolve_poll(
    handle: u64,
    transaction_id: u16,
    name: &str,
) -> Result<Option<[u8; 4]>, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    let Some(datagram) = state
        .udp_endpoints
        .receive(handle)
        .map_err(Error::Endpoint)?
    else {
        return Ok(None);
    };
    if datagram.source_ip != [10, 0, 2, 3]
        || datagram.source_port != 53
        || datagram.destination_port
            != state
                .udp_endpoints
                .local_port(handle)
                .map_err(Error::Endpoint)?
    {
        return Ok(None);
    }
    network::parse_dns_response(datagram.payload(), transaction_id, name).map_err(|_| Error::Packet)
}

pub(crate) fn dns_resolve_close(handle: u64) -> Result<(), Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    state.udp_endpoints.close(handle).map_err(Error::Endpoint)
}

pub(crate) fn dns_resolve(name: &str) -> Result<[u8; 4], Error> {
    let mut now = crate::scheduler::cpu_ticks()[0];
    let (start, mut sent) = dns_resolve_start(name, now)?;
    let deadline = now.saturating_add(300);

    if let UdpSendResult::NeighborResolutionPending { next_hop } = sent {
        loop {
            now = crate::scheduler::cpu_ticks()[0];
            if now >= deadline {
                let _ = dns_resolve_close(start.handle);
                return Err(Error::DnsTimeout);
            }
            if crate::network_runtime::arp_lookup(next_hop, now)?.is_some() {
                sent = dns_resolve_retry(start.handle, start.transaction_id, name, now)?;
                break;
            }
            crate::scheduler::yield_now();
            crate::arch::x86_64::wait_for_interrupt();
        }
    }

    loop {
        now = crate::scheduler::cpu_ticks()[0];
        if now >= deadline {
            let _ = dns_resolve_close(start.handle);
            return Err(Error::DnsTimeout);
        }
        if let Some(address) = dns_resolve_poll(start.handle, start.transaction_id, name)? {
            let _ = dns_resolve_close(start.handle);
            return Ok(address);
        }
        if matches!(sent, UdpSendResult::NeighborResolutionPending { .. }) {
            if let UdpSendResult::NeighborResolutionPending { .. } =
                dns_resolve_retry(start.handle, start.transaction_id, name, now)?
            {}
        }
        crate::scheduler::yield_now();
        crate::arch::x86_64::wait_for_interrupt();
    }
}
