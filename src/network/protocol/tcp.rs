use super::udp::{UDP_ENDPOINT_CAPACITY, UDP_RECEIVE_QUEUE_CAPACITY, UdpSocketError};
use super::{
    ETHERNET_HEADER_LENGTH, ETHERNET_MIN_FRAME_LENGTH, Error, IPV4_MIN_HEADER_LENGTH, Ipv4Packet,
    checksum, read_u16, write_u16,
};

pub const TCP_MAX_PAYLOAD_LENGTH: usize = 512;
pub const TCP_FLAG_FIN: u16 = 0x01;
pub const TCP_FLAG_SYN: u16 = 0x02;
pub const TCP_FLAG_RST: u16 = 0x04;
pub const TCP_FLAG_ACK: u16 = 0x10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TcpSegment<'a> {
    pub source_port: u16,
    pub destination_port: u16,
    pub sequence: u32,
    pub acknowledgement: u32,
    pub flags: u16,
    pub payload: &'a [u8],
}

pub fn parse_tcp_segment<'b>(packet: &Ipv4Packet<'b>) -> Result<TcpSegment<'b>, Error> {
    if packet.protocol != 6 || packet.payload.len() < 20 {
        return Err(Error::InvalidUdpLength);
    }
    let header_length = usize::from(packet.payload[12] >> 4) * 4;
    if !(20..=60).contains(&header_length) || header_length > packet.payload.len() {
        return Err(Error::InvalidUdpLength);
    }
    let source_port = read_u16(packet.payload, 0);
    let destination_port = read_u16(packet.payload, 2);
    if !tcp_checksum_is_valid(packet, packet.payload) {
        return Err(Error::InvalidUdpChecksum);
    }
    let flags = u16::from(packet.payload[13]);
    Ok(TcpSegment {
        source_port,
        destination_port,
        sequence: u32::from_be_bytes([
            packet.payload[4],
            packet.payload[5],
            packet.payload[6],
            packet.payload[7],
        ]),
        acknowledgement: u32::from_be_bytes([
            packet.payload[8],
            packet.payload[9],
            packet.payload[10],
            packet.payload[11],
        ]),
        flags,
        payload: &packet.payload[header_length..],
    })
}

pub fn build_tcp_ipv4_frame(
    output: &mut [u8],
    source_mac: [u8; 6],
    destination_mac: [u8; 6],
    source_ip: [u8; 4],
    destination_ip: [u8; 4],
    source_port: u16,
    destination_port: u16,
    sequence: u32,
    acknowledgement: u32,
    flags: u16,
    payload: &[u8],
) -> Result<usize, Error> {
    let tcp_length = 20usize
        .checked_add(payload.len())
        .ok_or(Error::PacketTooLarge)?;
    if tcp_length > TCP_MAX_PAYLOAD_LENGTH + 20 {
        return Err(Error::PacketTooLarge);
    }
    let ip_length = IPV4_MIN_HEADER_LENGTH
        .checked_add(tcp_length)
        .ok_or(Error::PacketTooLarge)?;
    let frame_length = ETHERNET_HEADER_LENGTH
        .checked_add(ip_length)
        .ok_or(Error::PacketTooLarge)?;
    if output.len() < frame_length.max(ETHERNET_MIN_FRAME_LENGTH) {
        return Err(Error::OutputTooSmall);
    }

    output[..ETHERNET_MIN_FRAME_LENGTH].fill(0);
    output[..6].copy_from_slice(&destination_mac);
    output[6..12].copy_from_slice(&source_mac);
    write_u16(output, 12, 0x0800);

    let ip = &mut output[ETHERNET_HEADER_LENGTH..ETHERNET_HEADER_LENGTH + ip_length];
    ip[0] = 0x45;
    write_u16(ip, 2, ip_length as u16);
    write_u16(ip, 4, 1);
    write_u16(ip, 6, 0);
    ip[8] = 64;
    ip[9] = 6;
    ip[12..16].copy_from_slice(&source_ip);
    ip[16..20].copy_from_slice(&destination_ip);
    let ip_checksum = checksum(&ip[..IPV4_MIN_HEADER_LENGTH]);
    write_u16(ip, 10, ip_checksum);

    let tcp = &mut ip[IPV4_MIN_HEADER_LENGTH..];
    tcp.fill(0);
    write_u16(tcp, 0, source_port);
    write_u16(tcp, 2, destination_port);
    tcp[4..8].copy_from_slice(&sequence.to_be_bytes());
    tcp[8..12].copy_from_slice(&acknowledgement.to_be_bytes());
    tcp[12] = 5 << 4;
    tcp[13] = flags as u8;
    write_u16(tcp, 14, 4096);
    tcp[20..].copy_from_slice(payload);

    let tcp_checksum = calculate_tcp_checksum(source_ip, destination_ip, tcp);
    write_u16(tcp, 16, tcp_checksum);
    Ok(frame_length.max(ETHERNET_MIN_FRAME_LENGTH))
}

fn tcp_checksum_is_valid(packet: &Ipv4Packet<'_>, tcp: &[u8]) -> bool {
    calculate_tcp_checksum(packet.source, packet.destination, tcp) == 0
}

fn calculate_tcp_checksum(source: [u8; 4], destination: [u8; 4], tcp: &[u8]) -> u16 {
    let mut sum = 0u32;
    for address in [source, destination] {
        for word in address.chunks_exact(2) {
            sum += u32::from(u16::from_be_bytes([word[0], word[1]]));
        }
    }
    sum += u32::from(6u16);
    sum += tcp.len() as u32;
    let mut index = 0;
    while index + 1 < tcp.len() {
        sum += u32::from(u16::from_be_bytes([tcp[index], tcp[index + 1]]));
        index += 2;
    }
    if index < tcp.len() {
        sum += u32::from(u16::from(tcp[index]) << 8);
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TcpState {
    Closed,
    SynSent,
    Established,
    FinWait,
}

#[derive(Clone, Copy)]
pub struct TcpConnection {
    pub handle: u64,
    pub owner: u64,
    pub state: TcpState,
    pub remote_ip: [u8; 4],
    pub remote_port: u16,
    pub local_port: u16,
    pub send_sequence: u32,
    pub receive_sequence: u32,
    messages: [Option<TcpReceiveMessage>; UDP_RECEIVE_QUEUE_CAPACITY],
    head: usize,
    tail: usize,
    length: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TcpReceiveMessage {
    pub source_ip: [u8; 4],
    pub source_port: u16,
    payload: [u8; TCP_MAX_PAYLOAD_LENGTH],
    payload_length: usize,
}

impl TcpReceiveMessage {
    pub fn payload(&self) -> &[u8] {
        &self.payload[..self.payload_length]
    }
}

impl TcpConnection {
    const EMPTY: Self = Self {
        handle: 0,
        owner: 0,
        state: TcpState::Closed,
        remote_ip: [0; 4],
        remote_port: 0,
        local_port: 0,
        send_sequence: 0,
        receive_sequence: 0,
        messages: [None; UDP_RECEIVE_QUEUE_CAPACITY],
        head: 0,
        tail: 0,
        length: 0,
    };

    pub fn receive(&mut self) -> Option<TcpReceiveMessage> {
        if self.length == 0 {
            return None;
        }
        let message = self.messages[self.head].take();
        self.head = (self.head + 1) % UDP_RECEIVE_QUEUE_CAPACITY;
        self.length -= 1;
        message
    }

    pub fn queue_receive(&mut self, source_ip: [u8; 4], source_port: u16, payload: &[u8]) -> bool {
        if payload.len() > TCP_MAX_PAYLOAD_LENGTH || self.length == UDP_RECEIVE_QUEUE_CAPACITY {
            return false;
        }
        let mut message = TcpReceiveMessage {
            source_ip,
            source_port,
            payload: [0; TCP_MAX_PAYLOAD_LENGTH],
            payload_length: payload.len(),
        };
        message.payload[..payload.len()].copy_from_slice(payload);
        self.messages[self.tail] = Some(message);
        self.tail = (self.tail + 1) % UDP_RECEIVE_QUEUE_CAPACITY;
        self.length += 1;
        true
    }
}

pub struct TcpSocketTable {
    connections: [TcpConnection; UDP_ENDPOINT_CAPACITY],
    next_handle: u64,
}

impl TcpSocketTable {
    pub const fn new() -> Self {
        Self {
            connections: [TcpConnection::EMPTY; UDP_ENDPOINT_CAPACITY],
            next_handle: 1,
        }
    }

    pub fn open(&mut self, owner: u64) -> Result<u64, UdpSocketError> {
        let Some(connection) = self
            .connections
            .iter_mut()
            .find(|connection| connection.handle == 0)
        else {
            return Err(UdpSocketError::TableFull);
        };
        let handle = self.next_handle;
        self.next_handle = handle.checked_add(1).ok_or(UdpSocketError::TableFull)?;
        *connection = TcpConnection {
            handle,
            owner,
            state: TcpState::Closed,
            remote_ip: [0; 4],
            remote_port: 0,
            local_port: 0,
            send_sequence: 0,
            receive_sequence: 0,
            messages: [None; UDP_RECEIVE_QUEUE_CAPACITY],
            head: 0,
            tail: 0,
            length: 0,
        };
        Ok(handle)
    }

    pub fn connection(&self, owner: u64, handle: u64) -> Option<&TcpConnection> {
        self.connections
            .iter()
            .find(|connection| connection.owner == owner && connection.handle == handle)
    }

    pub fn connection_mut(&mut self, owner: u64, handle: u64) -> Option<&mut TcpConnection> {
        self.connections
            .iter_mut()
            .find(|connection| connection.owner == owner && connection.handle == handle)
    }

    pub fn close(&mut self, owner: u64, handle: u64) -> bool {
        let Some(connection) = self
            .connections
            .iter_mut()
            .find(|connection| connection.owner == owner && connection.handle == handle)
        else {
            return false;
        };
        *connection = TcpConnection::EMPTY;
        true
    }

    pub fn close_process(&mut self, owner: u64) {
        for connection in &mut self.connections {
            if connection.owner == owner {
                *connection = TcpConnection::EMPTY;
            }
        }
    }

    pub fn find_connection(&self, remote_ip: [u8; 4], remote_port: u16) -> Option<(u64, u64)> {
        self.connections
            .iter()
            .find(|connection| {
                connection.handle != 0
                    && connection.remote_ip == remote_ip
                    && connection.remote_port == remote_port
            })
            .map(|connection| (connection.owner, connection.handle))
    }

    pub fn local_port_in_use(&self, port: u16) -> bool {
        self.connections
            .iter()
            .any(|connection| connection.handle != 0 && connection.local_port == port)
    }
}

impl Default for TcpSocketTable {
    fn default() -> Self {
        Self::new()
    }
}
