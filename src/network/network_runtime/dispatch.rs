use super::*;

pub(super) fn inspect_dhcp_frame(
    frame: &[u8],
    transaction_id: u32,
    client_mac: [u8; 6],
) -> Result<Option<DhcpMessage>, network::Error> {
    let ethernet = match network::parse_ethernet_frame(frame) {
        Ok(ethernet) if ethernet.ether_type == 0x0800 => ethernet,
        _ => return Ok(None),
    };
    let ipv4 = match network::parse_ipv4_packet(ethernet.payload) {
        Ok(packet) if packet.protocol == 17 => packet,
        _ => return Ok(None),
    };
    let udp = match network::parse_udp_datagram(&ipv4) {
        Ok(datagram) if datagram.source_port == 67 && datagram.destination_port == 68 => datagram,
        _ => return Ok(None),
    };
    network::parse_dhcp_message(udp.payload, transaction_id, client_mac).map(Some)
}

pub(super) fn dispatch_tcp_frame(state: &mut State, frame: &[u8], now: u64) -> Result<bool, Error> {
    let ethernet = match network::parse_ethernet_frame(frame) {
        Ok(ethernet) if ethernet.ether_type == 0x0800 => ethernet,
        _ => return Ok(false),
    };
    let ipv4 = match network::parse_ipv4_packet(ethernet.payload) {
        Ok(packet) if packet.protocol == 6 => packet,
        _ => return Ok(false),
    };
    let segment = match network::parse_tcp_segment(&ipv4) {
        Ok(segment) => segment,
        Err(_) => {
            state
                .service
                .as_mut()
                .ok_or(Error::NotInitialized)?
                .record_dropped_frame();
            return Ok(true);
        }
    };

    let Some((owner, handle)) = state
        .tcp_sockets
        .find_connection(ipv4.source, segment.source_port)
    else {
        return Ok(false);
    };
    let connection_snapshot = state
        .tcp_sockets
        .connection(owner, handle)
        .cloned()
        .ok_or(Error::Socket(UdpSocketError::InvalidHandle))?;

    if connection_snapshot.state == TcpState::SynSent
        && segment.flags & network::TCP_FLAG_SYN != 0
        && segment.flags & network::TCP_FLAG_ACK != 0
        && segment.acknowledgement == connection_snapshot.send_sequence.wrapping_add(1)
    {
        {
            let connection = state
                .tcp_sockets
                .connection_mut(owner, handle)
                .ok_or(Error::Socket(UdpSocketError::InvalidHandle))?;
            connection.receive_sequence = segment.sequence.wrapping_add(1);
            connection.state = TcpState::Established;
            connection.send_sequence = connection.send_sequence.wrapping_add(1);
        }
        send_tcp_control_frame(
            state,
            owner,
            handle,
            ethernet.source,
            segment,
            network::TCP_FLAG_ACK,
            &[],
            now,
        )?;
        state
            .service
            .as_mut()
            .ok_or(Error::NotInitialized)?
            .learn_ipv4_neighbor(ipv4.source, ethernet.source, now);
        return Ok(true);
    }
    if connection_snapshot.state == TcpState::Established
        && segment.destination_port == connection_snapshot.local_port
        && segment.acknowledgement >= connection_snapshot.send_sequence
    {
        if !segment.payload.is_empty() {
            let queued = state
                .tcp_sockets
                .connection_mut(owner, handle)
                .ok_or(Error::Socket(UdpSocketError::InvalidHandle))?
                .queue_receive(ipv4.source, segment.source_port, segment.payload);
            if !queued {
                state
                    .service
                    .as_mut()
                    .ok_or(Error::NotInitialized)?
                    .record_dropped_frame();
            } else {
                let connection = state
                    .tcp_sockets
                    .connection_mut(owner, handle)
                    .ok_or(Error::Socket(UdpSocketError::InvalidHandle))?;
                connection.receive_sequence =
                    segment.sequence.wrapping_add(segment.payload.len() as u32);
            }
        }
        if !segment.payload.is_empty() || segment.flags & network::TCP_FLAG_FIN != 0 {
            send_tcp_control_frame(
                state,
                owner,
                handle,
                ethernet.source,
                segment,
                network::TCP_FLAG_ACK,
                &[],
                now,
            )?;
        }
        if segment.flags & network::TCP_FLAG_FIN != 0 {
            if let Some(connection) = state.tcp_sockets.connection_mut(owner, handle) {
                connection.state = TcpState::FinWait;
            }
        }
        state
            .service
            .as_mut()
            .ok_or(Error::NotInitialized)?
            .learn_ipv4_neighbor(ipv4.source, ethernet.source, now);
        return Ok(true);
    }
    Ok(false)
}

pub(super) fn send_tcp_control_frame(
    state: &mut State,
    _owner: u64,
    handle: u64,
    destination_mac: [u8; 6],
    segment: network::TcpSegment<'_>,
    flags: u16,
    payload: &[u8],
    _now: u64,
) -> Result<(), Error> {
    let connection = state
        .tcp_sockets
        .connection_mut(_owner, handle)
        .ok_or(Error::Socket(UdpSocketError::InvalidHandle))?;
    let config = state
        .service
        .as_ref()
        .ok_or(Error::NotInitialized)?
        .config();
    let local_mac = state.device.as_ref().ok_or(Error::NotOnline)?.mac_address();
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
        flags,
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
    let _ = segment;
    Ok(())
}

pub(super) fn dispatch_udp_frame(state: &mut State, frame: &[u8], now: u64) -> Result<bool, Error> {
    let ethernet = match network::parse_ethernet_frame(frame) {
        Ok(ethernet) if ethernet.ether_type == 0x0800 => ethernet,
        _ => return Ok(false),
    };
    let ipv4 = match network::parse_ipv4_packet(ethernet.payload) {
        Ok(packet) if packet.protocol == 17 => packet,
        _ => return Ok(false),
    };
    let local_address = state
        .service
        .as_ref()
        .ok_or(Error::NotInitialized)?
        .config()
        .address();
    if ipv4.destination != local_address {
        return Ok(false);
    }
    let datagram = match network::parse_udp_datagram(&ipv4) {
        Ok(datagram) => datagram,
        Err(_) => return Ok(false),
    };
    let result = state.udp_endpoints.dispatch(ipv4.source, &datagram);
    match result {
        UdpDispatchResult::NoEndpoint => Ok(false),
        UdpDispatchResult::Delivered => {
            state
                .service
                .as_mut()
                .ok_or(Error::NotInitialized)?
                .learn_ipv4_neighbor(ipv4.source, ethernet.source, now);
            Ok(true)
        }
        UdpDispatchResult::QueueFull | UdpDispatchResult::PayloadTooLarge => {
            state
                .service
                .as_mut()
                .ok_or(Error::NotInitialized)?
                .record_dropped_frame();
            Ok(true)
        }
    }
}
