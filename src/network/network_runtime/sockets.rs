use super::*;

pub(crate) fn udp_bind(port: u16) -> Result<u64, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    if !state.online {
        return Err(Error::NotOnline);
    }
    state.udp_endpoints.bind(port).map_err(Error::Endpoint)
}

pub(crate) fn udp_receive(handle: u64) -> Result<Option<ReceivedUdpDatagram>, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    state.udp_endpoints.receive(handle).map_err(Error::Endpoint)
}

pub(crate) fn udp_close(handle: u64) -> Result<(), Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    state.udp_endpoints.close(handle).map_err(Error::Endpoint)
}

pub(crate) fn tcp_socket_open(owner: u64) -> Result<u64, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    if !state.online {
        return Err(Error::NotOnline);
    }
    state.tcp_sockets.open(owner).map_err(Error::Socket)
}

pub(crate) fn tcp_socket_connect(
    owner: u64,
    handle: u64,
    remote_ip: [u8; 4],
    remote_port: u16,
    now: u64,
) -> Result<TcpConnectResult, Error> {
    if remote_port == 0 {
        return Err(Error::Endpoint(network::Error::InvalidUdpEndpoint));
    }
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    if !state.online {
        return Err(Error::NotOnline);
    }

    if let Some(connection) = state.tcp_sockets.connection(owner, handle) {
        match connection.state {
            TcpState::Established => return Ok(TcpConnectResult::Connected),
            TcpState::Closed => {}
            TcpState::SynSent => {}
            TcpState::FinWait => return Err(Error::Endpoint(network::Error::InvalidUdpEndpoint)),
        }
    } else {
        return Err(Error::Socket(UdpSocketError::InvalidHandle));
    }

    let local_port = {
        let connection = state
            .tcp_sockets
            .connection(owner, handle)
            .ok_or(Error::Socket(UdpSocketError::InvalidHandle))?;
        if connection.state == TcpState::SynSent {
            connection.local_port
        } else {
            let mut selected = None;
            for port in 54000u16..=54003u16 {
                if !state.tcp_sockets.local_port_in_use(port) {
                    selected = Some(port);
                    break;
                }
            }
            selected.ok_or(Error::Endpoint(network::Error::UdpEndpointTableFull))?
        }
    };
    let send_sequence = if let Some(connection) = state.tcp_sockets.connection(owner, handle) {
        if connection.send_sequence != 0 {
            connection.send_sequence
        } else {
            let sequence = 0x10000000u32.wrapping_add(now as u32);
            let connection = state.tcp_sockets.connection_mut(owner, handle).unwrap();
            connection.local_port = local_port;
            connection.remote_ip = remote_ip;
            connection.remote_port = remote_port;
            connection.send_sequence = sequence;
            connection.receive_sequence = 0;
            connection.state = TcpState::SynSent;
            sequence
        }
    } else {
        return Err(Error::Socket(UdpSocketError::InvalidHandle));
    };

    let local_mac = state.device.as_ref().ok_or(Error::NotOnline)?.mac_address();
    let config = state
        .service
        .as_ref()
        .ok_or(Error::NotInitialized)?
        .config();
    let mut arp_request = [0; 60];
    match state
        .service
        .as_mut()
        .ok_or(Error::NotInitialized)?
        .resolve_next_hop(remote_ip, local_mac, now, &mut arp_request)
        .map_err(|_| Error::Packet)?
    {
        NeighborResolution::ArpRequest {
            next_hop: _,
            frame_length,
        } => {
            if let Err(error) = state
                .device
                .as_mut()
                .ok_or(Error::NotOnline)?
                .send_frame(&arp_request[..frame_length])
            {
                state.online = false;
                return Err(Error::Device(error));
            }
            Ok(TcpConnectResult::Pending)
        }
        NeighborResolution::Cached { mac, .. } => {
            let mut frame = [0; 1514];
            let frame_length = network::build_tcp_ipv4_frame(
                &mut frame,
                local_mac,
                mac,
                config.address(),
                remote_ip,
                local_port,
                remote_port,
                send_sequence,
                0,
                network::TCP_FLAG_SYN,
                &[],
            )
            .map_err(|_| Error::Packet)?;
            if let Err(error) = state
                .device
                .as_mut()
                .ok_or(Error::NotOnline)?
                .send_frame(&frame[..frame_length])
            {
                state.online = false;
                return Err(Error::Device(error));
            }
            Ok(TcpConnectResult::Pending)
        }
    }
}

pub(crate) fn tcp_socket_send(
    owner: u64,
    handle: u64,
    payload: &[u8],
    now: u64,
) -> Result<usize, Error> {
    if payload.is_empty() || payload.len() > network::TCP_MAX_PAYLOAD_LENGTH {
        return Err(Error::UdpPayloadTooLarge);
    }
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    let connection = state
        .tcp_sockets
        .connection(owner, handle)
        .cloned()
        .ok_or(Error::Socket(UdpSocketError::InvalidHandle))?;
    if connection.state != TcpState::Established {
        return Err(Error::Socket(UdpSocketError::NotBound));
    }

    let local_mac = state.device.as_ref().ok_or(Error::NotOnline)?.mac_address();
    let destination_mac = state
        .service
        .as_mut()
        .ok_or(Error::NotInitialized)?
        .arp_lookup(connection.remote_ip, now)
        .ok_or(Error::Socket(UdpSocketError::NotBound))?;
    let config = state
        .service
        .as_ref()
        .ok_or(Error::NotInitialized)?
        .config();
    let mut frame = [0; 1514];
    let frame_length = network::build_tcp_ipv4_frame(
        &mut frame,
        local_mac,
        destination_mac,
        config.address(),
        connection.remote_ip,
        connection.local_port,
        connection.remote_port,
        connection.send_sequence,
        connection.receive_sequence,
        network::TCP_FLAG_ACK,
        payload,
    )
    .map_err(|_| Error::Packet)?;
    if let Err(error) = state
        .device
        .as_mut()
        .ok_or(Error::NotOnline)?
        .send_frame(&frame[..frame_length])
    {
        state.online = false;
        return Err(Error::Device(error));
    }
    if let Some(connection) = state.tcp_sockets.connection_mut(owner, handle) {
        connection.send_sequence = connection.send_sequence.wrapping_add(payload.len() as u32);
    }
    Ok(payload.len())
}

pub(crate) fn tcp_socket_receive(
    owner: u64,
    handle: u64,
) -> Result<Option<network::TcpReceiveMessage>, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    let connection = state
        .tcp_sockets
        .connection_mut(owner, handle)
        .ok_or(Error::Socket(UdpSocketError::InvalidHandle))?;
    if connection.state != TcpState::Established {
        return Ok(None);
    }
    Ok(connection.receive())
}

pub(crate) fn tcp_socket_close(owner: u64, handle: u64, now: u64) -> Result<(), Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    let connection = state
        .tcp_sockets
        .connection(owner, handle)
        .cloned()
        .ok_or(Error::Socket(UdpSocketError::InvalidHandle))?;
    if connection.state == TcpState::Established {
        let local_mac = state.device.as_ref().ok_or(Error::NotOnline)?.mac_address();
        let destination_mac = state
            .service
            .as_mut()
            .ok_or(Error::NotInitialized)?
            .arp_lookup(connection.remote_ip, now)
            .ok_or(Error::Socket(UdpSocketError::NotBound))?;
        let config = state
            .service
            .as_ref()
            .ok_or(Error::NotInitialized)?
            .config();
        let mut frame = [0; 1514];
        let frame_length = network::build_tcp_ipv4_frame(
            &mut frame,
            local_mac,
            destination_mac,
            config.address(),
            connection.remote_ip,
            connection.local_port,
            connection.remote_port,
            connection.send_sequence,
            connection.receive_sequence,
            network::TCP_FLAG_FIN | network::TCP_FLAG_ACK,
            &[],
        )
        .map_err(|_| Error::Packet)?;
        if let Err(error) = state
            .device
            .as_mut()
            .ok_or(Error::NotOnline)?
            .send_frame(&frame[..frame_length])
        {
            state.online = false;
            return Err(Error::Device(error));
        }
    }
    if !state.tcp_sockets.close(owner, handle) {
        return Err(Error::Socket(UdpSocketError::InvalidHandle));
    }
    Ok(())
}

pub(crate) fn tcp_socket_close_process(owner: u64) {
    let mut state = NETWORK_RUNTIME.lock();
    state.tcp_sockets.close_process(owner);
}

pub(crate) fn udp_socket_open(owner: u64) -> Result<u64, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    if !state.online {
        return Err(Error::NotOnline);
    }
    state.udp_sockets.open(owner).map_err(Error::Socket)
}

pub(crate) fn udp_socket_bind(
    owner: u64,
    handle: u64,
    address: [u8; 4],
    port: u16,
) -> Result<(), Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    if !state.online {
        return Err(Error::NotOnline);
    }
    let local_address = state
        .service
        .as_ref()
        .ok_or(Error::NotInitialized)?
        .config()
        .address();
    if address != [0; 4] && address != local_address {
        return Err(Error::InvalidSocketAddress);
    }
    let endpoint = state.udp_endpoints.bind(port).map_err(Error::Endpoint)?;
    if let Err(error) = state.udp_sockets.bind(owner, handle, endpoint) {
        state
            .udp_endpoints
            .close(endpoint)
            .map_err(Error::Endpoint)?;
        return Err(Error::Socket(error));
    }
    Ok(())
}

pub(crate) fn udp_socket_receive(
    owner: u64,
    handle: u64,
) -> Result<Option<ReceivedUdpDatagram>, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    let endpoint = state
        .udp_sockets
        .endpoint(owner, handle)
        .map_err(Error::Socket)?;
    state
        .udp_endpoints
        .receive(endpoint)
        .map_err(Error::Endpoint)
}

pub(crate) fn udp_socket_close(owner: u64, handle: u64) -> Result<(), Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    if let Some(endpoint) = state
        .udp_sockets
        .close(owner, handle)
        .map_err(Error::Socket)?
    {
        state
            .udp_endpoints
            .close(endpoint)
            .map_err(Error::Endpoint)?;
    }
    Ok(())
}

pub(crate) fn udp_socket_close_process(owner: u64) -> Result<(), Error> {
    let mut state = NETWORK_RUNTIME.lock();
    let endpoints = state.udp_sockets.close_process(owner);
    let mut close_failed = false;
    for endpoint in endpoints.into_iter().flatten() {
        if state.udp_endpoints.close(endpoint).is_err() {
            close_failed = true;
        }
    }
    if close_failed {
        Err(Error::Endpoint(network::Error::InvalidUdpEndpoint))
    } else {
        Ok(())
    }
}

pub(crate) fn udp_send_to(
    handle: u64,
    destination: [u8; 4],
    destination_port: u16,
    payload: &[u8],
    now: u64,
) -> Result<UdpSendResult, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    send_udp_to_locked(
        &mut state,
        handle,
        destination,
        destination_port,
        payload,
        now,
    )
}

pub(crate) fn udp_socket_send_to(
    owner: u64,
    handle: u64,
    destination: [u8; 4],
    destination_port: u16,
    payload: &[u8],
    now: u64,
) -> Result<UdpSendResult, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    let endpoint = state
        .udp_sockets
        .endpoint(owner, handle)
        .map_err(Error::Socket)?;
    send_udp_to_locked(
        &mut state,
        endpoint,
        destination,
        destination_port,
        payload,
        now,
    )
}

pub(super) fn send_udp_to_locked(
    state: &mut State,
    handle: u64,
    destination: [u8; 4],
    destination_port: u16,
    payload: &[u8],
    now: u64,
) -> Result<UdpSendResult, Error> {
    if destination_port == 0 {
        return Err(Error::Endpoint(network::Error::InvalidUdpEndpoint));
    }
    if payload.len() > network::UDP_MAX_PAYLOAD_LENGTH {
        return Err(Error::UdpPayloadTooLarge);
    }
    if !state.online {
        return Err(Error::NotOnline);
    }

    let source_port = state
        .udp_endpoints
        .local_port(handle)
        .map_err(Error::Endpoint)?;
    let config = state
        .service
        .as_ref()
        .ok_or(Error::NotInitialized)?
        .config();
    let local_mac = state.device.as_ref().ok_or(Error::NotOnline)?.mac_address();
    let mut arp_request = [0; 60];
    match state
        .service
        .as_mut()
        .ok_or(Error::NotInitialized)?
        .resolve_next_hop(destination, local_mac, now, &mut arp_request)
        .map_err(|_| Error::Packet)?
    {
        NeighborResolution::Cached {
            next_hop: _,
            mac: destination_mac,
        } => {
            let mut frame = [0; 1514];
            let frame_length = network::build_udp_ipv4_frame(
                &mut frame,
                local_mac,
                destination_mac,
                config.address(),
                destination,
                source_port,
                destination_port,
                payload,
            )
            .map_err(|_| Error::Packet)?;
            if let Err(error) = state
                .device
                .as_mut()
                .ok_or(Error::NotOnline)?
                .send_frame(&frame[..frame_length])
            {
                state.online = false;
                return Err(Error::Device(error));
            }
            Ok(UdpSendResult::Sent)
        }
        NeighborResolution::ArpRequest {
            next_hop,
            frame_length,
        } => {
            if let Err(error) = state
                .device
                .as_mut()
                .ok_or(Error::NotOnline)?
                .send_frame(&arp_request[..frame_length])
            {
                state.online = false;
                return Err(Error::Device(error));
            }
            Ok(UdpSendResult::NeighborResolutionPending { next_hop })
        }
    }
}
