use super::*;

pub(crate) fn start_dhcp() -> Result<u32, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    if !state.online {
        return Err(Error::NotOnline);
    }
    if state.dhcp.is_some() {
        return Err(Error::DhcpAlreadyActive);
    }
    let client_mac = state.device.as_ref().ok_or(Error::NotOnline)?.mac_address();
    let transaction_id = (crate::scheduler::cpu_ticks()[0] as u32)
        ^ u32::from_be_bytes([client_mac[0], client_mac[1], client_mac[2], client_mac[3]]);
    let mut frame = [0; 1514];
    let length = network::build_dhcp_discover_frame(&mut frame, transaction_id, client_mac)
        .map_err(|_| Error::Packet)?;
    state.dhcp = Some(DhcpTransaction {
        transaction_id,
        client_mac,
        mailbox: DhcpMailbox::new(),
    });
    if let Err(error) = state
        .device
        .as_mut()
        .ok_or(Error::NotOnline)?
        .send_frame(&frame[..length])
    {
        state.dhcp = None;
        state.online = false;
        return Err(Error::Device(error));
    }
    Ok(transaction_id)
}

pub(crate) fn send_dhcp_request(
    transaction_id: u32,
    offered_address: [u8; 4],
    server_identifier: [u8; 4],
) -> Result<(), Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    let transaction = state.dhcp.as_ref().ok_or(Error::NoDhcpTransaction)?;
    if transaction.transaction_id != transaction_id {
        return Err(Error::DhcpTransactionMismatch);
    }
    let mut frame = [0; 1514];
    let length = network::build_dhcp_request_frame(
        &mut frame,
        transaction_id,
        transaction.client_mac,
        offered_address,
        server_identifier,
    )
    .map_err(|_| Error::Packet)?;
    if let Err(error) = state
        .device
        .as_mut()
        .ok_or(Error::NotOnline)?
        .send_frame(&frame[..length])
    {
        state.online = false;
        return Err(Error::Device(error));
    }
    Ok(())
}

pub(crate) fn take_dhcp_message(transaction_id: u32) -> Result<Option<DhcpMessage>, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    let transaction = state.dhcp.as_mut().ok_or(Error::NoDhcpTransaction)?;
    if transaction.transaction_id != transaction_id {
        return Err(Error::DhcpTransactionMismatch);
    }
    Ok(transaction.mailbox.pop())
}

pub(crate) fn finish_dhcp(transaction_id: u32, config: Ipv4Config) -> Result<(), Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    let transaction = state.dhcp.as_ref().ok_or(Error::NoDhcpTransaction)?;
    if transaction.transaction_id != transaction_id {
        return Err(Error::DhcpTransactionMismatch);
    }
    state
        .service
        .as_mut()
        .ok_or(Error::NotInitialized)?
        .set_config(config);
    state.dhcp = None;
    Ok(())
}

pub(crate) fn cancel_dhcp(transaction_id: u32) {
    let mut state = NETWORK_RUNTIME.lock();
    if state
        .dhcp
        .as_ref()
        .is_some_and(|transaction| transaction.transaction_id == transaction_id)
    {
        state.dhcp = None;
    }
}
