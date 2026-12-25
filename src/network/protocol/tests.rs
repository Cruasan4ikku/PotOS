use super::*;

const SOURCE_MAC: [u8; 6] = [2, 0, 0, 0, 0, 1];
const DESTINATION_MAC: [u8; 6] = [2, 0, 0, 0, 0, 2];
const SOURCE_IP: [u8; 4] = [192, 0, 2, 1];
const DESTINATION_IP: [u8; 4] = [192, 0, 2, 2];
const TEST_GATEWAY_IP: [u8; 4] = [192, 0, 2, 254];

fn test_frame() -> [u8; ETHERNET_MIN_FRAME_LENGTH] {
    let mut frame = [0; ETHERNET_MIN_FRAME_LENGTH];
    build_udp_ipv4_frame(
        &mut frame,
        SOURCE_MAC,
        DESTINATION_MAC,
        SOURCE_IP,
        DESTINATION_IP,
        12345,
        54321,
        b"test payload",
    )
    .unwrap();
    frame
}

#[test]
fn builds_dhcp_discover_and_parses_a_matching_offer() {
    const TRANSACTION_ID: u32 = 0x1234_5678;
    let mut frame = [0; 1514];
    let frame_length = build_dhcp_discover_frame(&mut frame, TRANSACTION_ID, SOURCE_MAC).unwrap();
    let ethernet = parse_ethernet_frame(&frame[..frame_length]).unwrap();
    assert_eq!(ethernet.destination, [0xFF; 6]);
    let ipv4 = parse_ipv4_packet(ethernet.payload).unwrap();
    assert_eq!(ipv4.source, [0; 4]);
    assert_eq!(ipv4.destination, [0xFF; 4]);
    let udp = parse_udp_datagram(&ipv4).unwrap();
    assert_eq!((udp.source_port, udp.destination_port), (68, 67));
    assert_eq!(
        parse_dhcp_message(udp.payload, TRANSACTION_ID, SOURCE_MAC),
        Err(Error::InvalidDhcpMessage)
    );

    let mut offer = [0; dhcp::DHCP_FIXED_LENGTH + 32];
    offer[0] = 2;
    offer[1] = 1;
    offer[2] = 6;
    offer[4..8].copy_from_slice(&TRANSACTION_ID.to_be_bytes());
    offer[16..20].copy_from_slice(&[10, 0, 2, 77]);
    offer[28..34].copy_from_slice(&SOURCE_MAC);
    offer[236..240].copy_from_slice(&[99, 130, 83, 99]);
    offer[240..264].copy_from_slice(&[
        53, 1, 2, 1, 4, 255, 255, 255, 0, 3, 4, 10, 0, 2, 2, 54, 4, 10, 0, 2, 2, 255, 0, 0,
    ]);
    let message = parse_dhcp_message(&offer[..263], TRANSACTION_ID, SOURCE_MAC).unwrap();
    assert_eq!(message.message_type, DhcpMessageType::Offer);
    assert_eq!(message.offered_address, [10, 0, 2, 77]);
    assert_eq!(
        message.configuration().unwrap(),
        Ipv4Config::new([10, 0, 2, 77], 24, [10, 0, 2, 2]).unwrap()
    );
}

#[test]
fn rejects_dhcp_mismatches_and_non_contiguous_subnet_masks() {
    const TRANSACTION_ID: u32 = 0xAABB_CCDD;
    let client_mac = SOURCE_MAC;
    let mut response = [0; dhcp::DHCP_FIXED_LENGTH + 24];
    response[0] = 2;
    response[1] = 1;
    response[2] = 6;
    response[4..8].copy_from_slice(&TRANSACTION_ID.to_be_bytes());
    response[16..20].copy_from_slice(&[10, 0, 2, 77]);
    response[28..34].copy_from_slice(&client_mac);
    response[236..240].copy_from_slice(&[99, 130, 83, 99]);
    response[240..262].copy_from_slice(&[
        53, 1, 2, 1, 4, 255, 0, 255, 0, 3, 4, 10, 0, 2, 2, 54, 4, 10, 0, 2, 2, 255,
    ]);
    assert_eq!(
        parse_dhcp_message(&response, TRANSACTION_ID.wrapping_add(1), client_mac),
        Err(Error::InvalidDhcpMessage)
    );
    let parsed = parse_dhcp_message(&response, TRANSACTION_ID, client_mac).unwrap();
    assert_eq!(parsed.configuration(), Err(Error::InvalidDhcpOptions));
}

#[test]
fn udp_endpoints_dispatch_datagrams_in_order_and_enforce_bounds() {
    let mut endpoints = UdpEndpointTable::new();
    assert_eq!(endpoints.bind(0), Err(Error::InvalidUdpEndpoint));
    let handle = endpoints.bind(8080).unwrap();
    assert_eq!(endpoints.bind(8080), Err(Error::UdpPortInUse));

    for value in 0..udp::UDP_RECEIVE_QUEUE_CAPACITY {
        let payload = [value as u8];
        let datagram = UdpDatagram {
            source_port: 1000 + value as u16,
            destination_port: 8080,
            payload: &payload,
        };
        assert_eq!(
            endpoints.dispatch(DESTINATION_IP, &datagram),
            UdpDispatchResult::Delivered
        );
    }
    let extra = UdpDatagram {
        source_port: 2000,
        destination_port: 8080,
        payload: b"extra",
    };
    assert_eq!(
        endpoints.dispatch(DESTINATION_IP, &extra),
        UdpDispatchResult::QueueFull
    );
    let too_large = [0; UDP_MAX_PAYLOAD_LENGTH + 1];
    let oversized = UdpDatagram {
        source_port: 2001,
        destination_port: 8080,
        payload: &too_large,
    };
    assert_eq!(
        endpoints.dispatch(DESTINATION_IP, &oversized),
        UdpDispatchResult::PayloadTooLarge
    );

    for value in 0..udp::UDP_RECEIVE_QUEUE_CAPACITY {
        let message = endpoints.receive(handle).unwrap().unwrap();
        assert_eq!(message.source_ip, DESTINATION_IP);
        assert_eq!(message.source_port, 1000 + value as u16);
        assert_eq!(message.destination_port, 8080);
        assert_eq!(message.payload(), &[value as u8]);
    }
    assert_eq!(endpoints.receive(handle), Ok(None));
    endpoints.close(handle).unwrap();
    assert_eq!(endpoints.receive(handle), Err(Error::InvalidUdpEndpoint));
}

#[test]
fn udp_sockets_are_process_owned_and_release_bound_endpoints_on_exit() {
    let mut sockets = UdpSocketTable::new();
    assert_eq!(sockets.open(0), Err(UdpSocketError::InvalidOwner));

    let first = sockets.open(10).unwrap();
    let second = sockets.open(10).unwrap();
    let other_process = sockets.open(11).unwrap();
    assert_eq!(sockets.endpoint(10, first), Err(UdpSocketError::NotBound));
    sockets.bind(10, first, 101).unwrap();
    sockets.bind(10, second, 102).unwrap();
    assert_eq!(sockets.endpoint(10, first), Ok(101));
    assert_eq!(
        sockets.endpoint(11, first),
        Err(UdpSocketError::InvalidHandle)
    );
    assert_eq!(
        sockets.bind(10, first, 103),
        Err(UdpSocketError::AlreadyBound)
    );
    assert_eq!(sockets.close(11, first), Err(UdpSocketError::InvalidHandle));

    assert_eq!(
        sockets.close_process(10),
        [Some(101), Some(102), None, None]
    );
    assert_eq!(
        sockets.endpoint(10, first),
        Err(UdpSocketError::InvalidHandle)
    );
    assert_eq!(sockets.close(11, other_process), Ok(None));
}

#[test]
fn builds_and_parses_arp_requests_and_replies() {
    let mut frame = [0; ETHERNET_MIN_FRAME_LENGTH];
    let length =
        build_arp_request_frame(&mut frame, SOURCE_MAC, SOURCE_IP, DESTINATION_IP).unwrap();
    assert_eq!(length, ETHERNET_MIN_FRAME_LENGTH);
    let ethernet = parse_ethernet_frame(&frame).unwrap();
    assert_eq!(ethernet.destination, [0xFF; 6]);
    assert_eq!(ethernet.source, SOURCE_MAC);
    assert_eq!(ethernet.ether_type, 0x0806);
    assert_eq!(
        parse_arp_packet(ethernet.payload),
        Ok(ArpPacket {
            operation: ArpOperation::Request,
            sender_mac: SOURCE_MAC,
            sender_ip: SOURCE_IP,
            target_mac: [0; 6],
            target_ip: DESTINATION_IP,
        })
    );

    let length = build_arp_reply_frame(
        &mut frame,
        DESTINATION_MAC,
        DESTINATION_IP,
        SOURCE_MAC,
        SOURCE_IP,
    )
    .unwrap();
    assert_eq!(length, ETHERNET_MIN_FRAME_LENGTH);
    let ethernet = parse_ethernet_frame(&frame).unwrap();
    assert_eq!(ethernet.destination, SOURCE_MAC);
    assert_eq!(ethernet.source, DESTINATION_MAC);
    assert_eq!(
        parse_arp_packet(ethernet.payload),
        Ok(ArpPacket {
            operation: ArpOperation::Reply,
            sender_mac: DESTINATION_MAC,
            sender_ip: DESTINATION_IP,
            target_mac: SOURCE_MAC,
            target_ip: SOURCE_IP,
        })
    );
}

#[test]
fn rejects_invalid_arp_hardware_format_and_operation() {
    let mut frame = [0; ETHERNET_MIN_FRAME_LENGTH];
    build_arp_request_frame(&mut frame, SOURCE_MAC, SOURCE_IP, DESTINATION_IP).unwrap();
    let ethernet = parse_ethernet_frame(&frame).unwrap();
    assert_eq!(
        parse_arp_packet(&ethernet.payload[..ARP_PACKET_LENGTH - 1]),
        Err(Error::InvalidArpPacket)
    );

    frame[ETHERNET_HEADER_LENGTH + 1] = 2;
    let ethernet = parse_ethernet_frame(&frame).unwrap();
    assert_eq!(
        parse_arp_packet(ethernet.payload),
        Err(Error::InvalidArpPacket)
    );

    build_arp_request_frame(&mut frame, SOURCE_MAC, SOURCE_IP, DESTINATION_IP).unwrap();
    write_u16(&mut frame, ETHERNET_HEADER_LENGTH + 6, 3);
    let ethernet = parse_ethernet_frame(&frame).unwrap();
    assert_eq!(
        parse_arp_packet(ethernet.payload),
        Err(Error::UnsupportedArpOperation)
    );
}

#[test]
fn validates_static_ipv4_address_and_gateway_configuration() {
    let config = Ipv4Config::new(SOURCE_IP, 24, TEST_GATEWAY_IP).unwrap();
    assert_eq!(config.address(), SOURCE_IP);
    assert_eq!(config.prefix_length(), 24);
    assert_eq!(config.gateway(), TEST_GATEWAY_IP);
    assert!(config.contains(DESTINATION_IP));
    assert!(!config.contains([192, 0, 3, 1]));

    assert_eq!(
        Ipv4Config::new(SOURCE_IP, 0, TEST_GATEWAY_IP),
        Err(Error::InvalidIpv4Configuration)
    );
    assert_eq!(
        Ipv4Config::new([192, 0, 2, 0], 24, TEST_GATEWAY_IP),
        Err(Error::InvalidIpv4Configuration)
    );
    assert_eq!(
        Ipv4Config::new(SOURCE_IP, 24, [192, 0, 3, 1]),
        Err(Error::InvalidIpv4Configuration)
    );
}

#[test]
fn arp_cache_refreshes_expires_and_replaces_bounded_entries() {
    let mut cache = ArpCache::new();
    assert!(cache.learn(DESTINATION_IP, DESTINATION_MAC, 100));
    assert_eq!(cache.lookup(DESTINATION_IP, 3_099), Some(DESTINATION_MAC));
    assert_eq!(cache.lookup(DESTINATION_IP, 3_100), None);
    assert_eq!(cache.len(3_100), 0);

    for index in 1..=ARP_CACHE_CAPACITY {
        assert!(cache.learn([10, 0, 0, index as u8], [2, 0, 0, 0, 1, index as u8], 4_000));
    }
    assert!(cache.learn([10, 0, 1, 1], [2, 0, 0, 0, 2, 1], 4_000));
    assert_eq!(cache.lookup([10, 0, 0, 1], 4_001), None);
    assert_eq!(cache.lookup([10, 0, 1, 1], 4_001), Some([2, 0, 0, 0, 2, 1]));
}

#[test]
fn network_service_learns_neighbors_and_answers_local_arp_requests() {
    let config = Ipv4Config::new(SOURCE_IP, 24, TEST_GATEWAY_IP).unwrap();
    let mut service = NetworkService::new(config);
    let mut request = [0; ETHERNET_MIN_FRAME_LENGTH];
    let request_length =
        build_arp_request_frame(&mut request, DESTINATION_MAC, DESTINATION_IP, SOURCE_IP).unwrap();
    let mut response = [0; ETHERNET_MIN_FRAME_LENGTH];
    let response_length = service
        .process_frame(&request[..request_length], SOURCE_MAC, 100, &mut response)
        .unwrap()
        .unwrap();

    assert_eq!(service.arp_cache_len(100), 1);
    assert_eq!(service.dropped_frames(), 0);
    assert_eq!(
        service.arp_cache.lookup(DESTINATION_IP, 101),
        Some(DESTINATION_MAC)
    );
    let ethernet = parse_ethernet_frame(&response[..response_length]).unwrap();
    assert_eq!(ethernet.destination, DESTINATION_MAC);
    assert_eq!(ethernet.source, SOURCE_MAC);
    assert_eq!(
        parse_arp_packet(ethernet.payload).unwrap(),
        ArpPacket {
            operation: ArpOperation::Reply,
            sender_mac: SOURCE_MAC,
            sender_ip: SOURCE_IP,
            target_mac: DESTINATION_MAC,
            target_ip: DESTINATION_IP,
        }
    );
}

#[test]
fn network_service_learns_ipv4_neighbors_without_an_endpoint_handler() {
    let config = Ipv4Config::new(SOURCE_IP, 24, TEST_GATEWAY_IP).unwrap();
    let mut service = NetworkService::new(config);
    let mut frame = [0; ETHERNET_MIN_FRAME_LENGTH];
    let frame_length = build_udp_ipv4_frame(
        &mut frame,
        DESTINATION_MAC,
        SOURCE_MAC,
        DESTINATION_IP,
        SOURCE_IP,
        12345,
        54321,
        b"unhandled",
    )
    .unwrap();
    let mut response = [0; ETHERNET_MIN_FRAME_LENGTH];
    assert_eq!(
        service
            .process_frame(&frame[..frame_length], SOURCE_MAC, 100, &mut response)
            .unwrap(),
        None
    );
    assert_eq!(
        service.arp_cache.lookup(DESTINATION_IP, 101),
        Some(DESTINATION_MAC)
    );
    assert_eq!(service.dropped_frames(), 1);
}

#[test]
fn resolves_local_peers_and_remote_peers_through_the_gateway() {
    let config = Ipv4Config::new(SOURCE_IP, 24, TEST_GATEWAY_IP).unwrap();
    let mut service = NetworkService::new(config);
    let mut request = [0; ETHERNET_MIN_FRAME_LENGTH];

    assert_eq!(
        service
            .resolve_next_hop(DESTINATION_IP, SOURCE_MAC, 100, &mut request)
            .unwrap(),
        NeighborResolution::ArpRequest {
            next_hop: DESTINATION_IP,
            frame_length: ETHERNET_MIN_FRAME_LENGTH,
        }
    );
    let ethernet = parse_ethernet_frame(&request).unwrap();
    assert_eq!(
        parse_arp_packet(ethernet.payload).unwrap().target_ip,
        DESTINATION_IP
    );

    assert_eq!(
        service
            .resolve_next_hop([203, 0, 113, 9], SOURCE_MAC, 100, &mut request)
            .unwrap(),
        NeighborResolution::ArpRequest {
            next_hop: TEST_GATEWAY_IP,
            frame_length: ETHERNET_MIN_FRAME_LENGTH,
        }
    );
    assert_eq!(
        parse_arp_packet(parse_ethernet_frame(&request).unwrap().payload)
            .unwrap()
            .target_ip,
        TEST_GATEWAY_IP
    );

    assert!(
        service
            .arp_cache
            .learn(TEST_GATEWAY_IP, DESTINATION_MAC, 100)
    );
    assert_eq!(
        service
            .resolve_next_hop([203, 0, 113, 9], SOURCE_MAC, 101, &mut request)
            .unwrap(),
        NeighborResolution::Cached {
            next_hop: TEST_GATEWAY_IP,
            mac: DESTINATION_MAC,
        }
    );
}

#[test]
fn changing_ipv4_configuration_clears_the_arp_cache() {
    let config = Ipv4Config::new(SOURCE_IP, 24, TEST_GATEWAY_IP).unwrap();
    let mut service = NetworkService::new(config);
    assert!(
        service
            .arp_cache
            .learn(DESTINATION_IP, DESTINATION_MAC, 100)
    );
    assert_eq!(service.arp_cache_len(101), 1);

    let updated = Ipv4Config::new([192, 0, 2, 3], 24, TEST_GATEWAY_IP).unwrap();
    service.set_config(updated);
    assert_eq!(service.config(), updated);
    assert_eq!(service.arp_cache_len(101), 0);
}

#[test]
fn builds_and_parses_udp_over_ipv4_ethernet_frame() {
    let frame = test_frame();
    let ethernet = parse_ethernet_frame(&frame).unwrap();
    assert_eq!(ethernet.destination, DESTINATION_MAC);
    assert_eq!(ethernet.source, SOURCE_MAC);
    assert_eq!(ethernet.ether_type, 0x0800);

    let ipv4 = parse_ipv4_packet(ethernet.payload).unwrap();
    assert_eq!(ipv4.source, SOURCE_IP);
    assert_eq!(ipv4.destination, DESTINATION_IP);
    assert_eq!(ipv4.protocol, 17);

    let udp = parse_udp_datagram(&ipv4).unwrap();
    assert_eq!(udp.source_port, 12345);
    assert_eq!(udp.destination_port, 54321);
    assert_eq!(udp.payload, b"test payload");
}

#[test]
fn builds_and_parses_dns_a_queries_and_responses() {
    let mut query = [0; DNS_MAX_QUERY_LENGTH];
    let query_length = build_dns_query(&mut query, 0x1234, "example.test").unwrap();
    assert_eq!(
        &query[0..12],
        &[0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(
        &query[12..20],
        &[7, b'e', b'x', b'a', b'm', b'p', b'l', b'e']
    );
    assert_eq!(&query[20..26], &[4, b't', b'e', b's', b't', 0]);

    let mut response = [0; 64];
    response[0..12].copy_from_slice(&[0x12, 0x34, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0]);
    response[12..26].copy_from_slice(&[
        7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 4, b't', b'e', b's', b't', 0,
    ]);
    response[26..30].copy_from_slice(&[0, 1, 0, 1]);
    response[30..42].copy_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
    response[42..46].copy_from_slice(&[192, 0, 2, 123]);
    assert_eq!(
        parse_dns_response(&response[..46], 0x1234, "example.test"),
        Ok(Some([192, 0, 2, 123]))
    );
    assert_eq!(
        build_dns_query(&mut query, 1, ""),
        Err(Error::InvalidDnsName)
    );
    assert_eq!(
        build_dns_query(&mut query, 1, ".bad"),
        Err(Error::InvalidDnsName)
    );
    assert_eq!(
        build_dns_query(&mut query, 1, "bad/name"),
        Err(Error::InvalidDnsName)
    );
    assert_eq!(
        parse_dns_response(&query[..query_length], 0x1234, "example.test"),
        Err(Error::InvalidDnsMessage)
    );
}

#[test]
fn builds_and_parses_bounded_http_responses() {
    let response = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK";
    assert_eq!(
        parse_http_response(response),
        Ok(HttpResponse {
            status: 200,
            body: b"OK",
        })
    );
    assert_eq!(
        parse_http_response(b"NOT HTTP\r\n\r\n"),
        Err(Error::InvalidHttpMessage)
    );
}

#[test]
fn builds_and_parses_tcp_over_ipv4_frames() {
    let mut frame = [0; ETHERNET_MIN_FRAME_LENGTH + IPV4_MIN_HEADER_LENGTH + 20 + 11];
    let length = build_tcp_ipv4_frame(
        &mut frame,
        SOURCE_MAC,
        DESTINATION_MAC,
        SOURCE_IP,
        DESTINATION_IP,
        54000,
        80,
        0x1000_0001,
        0x2000_0001,
        TCP_FLAG_ACK,
        b"tcp-payload",
    )
    .unwrap();
    let ethernet = parse_ethernet_frame(&frame[..length]).unwrap();
    let ipv4 = parse_ipv4_packet(ethernet.payload).unwrap();
    let tcp = parse_tcp_segment(&ipv4).unwrap();
    assert_eq!(ipv4.protocol, 6);
    assert_eq!(tcp.source_port, 54000);
    assert_eq!(tcp.destination_port, 80);
    assert_eq!(tcp.sequence, 0x1000_0001);
    assert_eq!(tcp.acknowledgement, 0x2000_0001);
    assert_eq!(tcp.flags, TCP_FLAG_ACK);
    assert_eq!(tcp.payload, b"tcp-payload");
}

#[test]
fn rejects_truncated_and_corrupt_ethernet_and_ipv4_packets() {
    assert_eq!(
        parse_ethernet_frame(&[0; ETHERNET_HEADER_LENGTH - 1]),
        Err(Error::TruncatedEthernetFrame)
    );

    let mut frame = test_frame();
    frame[ETHERNET_HEADER_LENGTH] = 0x65;
    let ethernet = parse_ethernet_frame(&frame).unwrap();
    assert_eq!(
        parse_ipv4_packet(ethernet.payload),
        Err(Error::InvalidIpv4Version)
    );

    let mut frame = test_frame();
    frame[ETHERNET_HEADER_LENGTH + 10] ^= 1;
    let ethernet = parse_ethernet_frame(&frame).unwrap();
    assert_eq!(
        parse_ipv4_packet(ethernet.payload),
        Err(Error::InvalidIpv4Checksum)
    );
}

#[test]
fn rejects_fragmented_ipv4_packets_and_invalid_udp_checksums() {
    let mut frame = test_frame();
    write_u16(&mut frame, ETHERNET_HEADER_LENGTH + 6, 0x2000);
    frame[ETHERNET_HEADER_LENGTH + 10..ETHERNET_HEADER_LENGTH + 12].fill(0);
    let ip_header = &frame[ETHERNET_HEADER_LENGTH..ETHERNET_HEADER_LENGTH + 20];
    let ip_checksum = checksum(ip_header);
    write_u16(&mut frame, ETHERNET_HEADER_LENGTH + 10, ip_checksum);
    let ethernet = parse_ethernet_frame(&frame).unwrap();
    assert_eq!(
        parse_ipv4_packet(ethernet.payload),
        Err(Error::FragmentedIpv4Packet)
    );

    let mut frame = test_frame();
    frame[ETHERNET_HEADER_LENGTH + IPV4_MIN_HEADER_LENGTH + udp::UDP_HEADER_LENGTH] ^= 1;
    let ethernet = parse_ethernet_frame(&frame).unwrap();
    let ipv4 = parse_ipv4_packet(ethernet.payload).unwrap();
    assert_eq!(parse_udp_datagram(&ipv4), Err(Error::InvalidUdpChecksum));
}

#[test]
fn rejects_short_ipv4_and_udp_lengths_and_small_output_buffers() {
    let mut frame = test_frame();
    write_u16(&mut frame, ETHERNET_HEADER_LENGTH + 2, 19);
    frame[ETHERNET_HEADER_LENGTH + 10..ETHERNET_HEADER_LENGTH + 12].fill(0);
    let ip_header = &frame[ETHERNET_HEADER_LENGTH..ETHERNET_HEADER_LENGTH + 20];
    let ip_checksum = checksum(ip_header);
    write_u16(&mut frame, ETHERNET_HEADER_LENGTH + 10, ip_checksum);
    let ethernet = parse_ethernet_frame(&frame).unwrap();
    assert_eq!(
        parse_ipv4_packet(ethernet.payload),
        Err(Error::InvalidIpv4TotalLength)
    );

    let mut frame = test_frame();
    write_u16(
        &mut frame,
        ETHERNET_HEADER_LENGTH + IPV4_MIN_HEADER_LENGTH + 4,
        7,
    );
    frame[ETHERNET_HEADER_LENGTH + 10..ETHERNET_HEADER_LENGTH + 12].fill(0);
    let ip_header = &frame[ETHERNET_HEADER_LENGTH..ETHERNET_HEADER_LENGTH + 20];
    let ip_checksum = checksum(ip_header);
    write_u16(&mut frame, ETHERNET_HEADER_LENGTH + 10, ip_checksum);
    let ethernet = parse_ethernet_frame(&frame).unwrap();
    let ipv4 = parse_ipv4_packet(ethernet.payload).unwrap();
    assert_eq!(parse_udp_datagram(&ipv4), Err(Error::InvalidUdpLength));

    let mut short_output = [0; ETHERNET_MIN_FRAME_LENGTH - 1];
    assert_eq!(
        build_udp_ipv4_frame(
            &mut short_output,
            SOURCE_MAC,
            DESTINATION_MAC,
            SOURCE_IP,
            DESTINATION_IP,
            1,
            2,
            b"x",
        ),
        Err(Error::OutputTooSmall)
    );
}
