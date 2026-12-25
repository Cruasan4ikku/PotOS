use super::{
    ETHERNET_HEADER_LENGTH, ETHERNET_MIN_FRAME_LENGTH, Error, IPV4_MAX_PACKET_LENGTH,
    IPV4_MIN_HEADER_LENGTH, Ipv4Packet, add_words, checksum, fold_sum, read_u16, write_u16,
};

pub(super) const UDP_HEADER_LENGTH: usize = 8;
pub(super) const UDP_ENDPOINT_CAPACITY: usize = 4;
pub(super) const UDP_RECEIVE_QUEUE_CAPACITY: usize = 4;
pub const UDP_MAX_PAYLOAD_LENGTH: usize = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UdpDatagram<'a> {
    pub source_port: u16,
    pub destination_port: u16,
    pub payload: &'a [u8],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReceivedUdpDatagram {
    pub source_ip: [u8; 4],
    pub source_port: u16,
    pub destination_port: u16,
    payload: [u8; UDP_MAX_PAYLOAD_LENGTH],
    payload_length: usize,
}

impl ReceivedUdpDatagram {
    const EMPTY: Self = Self {
        source_ip: [0; 4],
        source_port: 0,
        destination_port: 0,
        payload: [0; UDP_MAX_PAYLOAD_LENGTH],
        payload_length: 0,
    };

    pub fn payload(&self) -> &[u8] {
        &self.payload[..self.payload_length]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UdpDispatchResult {
    Delivered,
    NoEndpoint,
    QueueFull,
    PayloadTooLarge,
}

struct UdpEndpoint {
    handle: u64,
    port: u16,
    messages: [Option<ReceivedUdpDatagram>; UDP_RECEIVE_QUEUE_CAPACITY],
    head: usize,
    tail: usize,
    length: usize,
}

impl UdpEndpoint {
    const EMPTY: Self = Self {
        handle: 0,
        port: 0,
        messages: [None; UDP_RECEIVE_QUEUE_CAPACITY],
        head: 0,
        tail: 0,
        length: 0,
    };
}

pub struct UdpEndpointTable {
    endpoints: [UdpEndpoint; UDP_ENDPOINT_CAPACITY],
    next_handle: u64,
}

impl UdpEndpointTable {
    pub const fn new() -> Self {
        Self {
            endpoints: [const { UdpEndpoint::EMPTY }; UDP_ENDPOINT_CAPACITY],
            next_handle: 1,
        }
    }

    pub fn bind(&mut self, port: u16) -> Result<u64, Error> {
        if port == 0 {
            return Err(Error::InvalidUdpEndpoint);
        }
        if self
            .endpoints
            .iter()
            .any(|endpoint| endpoint.handle != 0 && endpoint.port == port)
        {
            return Err(Error::UdpPortInUse);
        }
        let Some(endpoint) = self
            .endpoints
            .iter_mut()
            .find(|endpoint| endpoint.handle == 0)
        else {
            return Err(Error::UdpEndpointTableFull);
        };
        let handle = self.next_handle;
        self.next_handle = handle.checked_add(1).ok_or(Error::UdpEndpointTableFull)?;
        *endpoint = UdpEndpoint {
            handle,
            port,
            messages: [None; UDP_RECEIVE_QUEUE_CAPACITY],
            head: 0,
            tail: 0,
            length: 0,
        };
        Ok(handle)
    }

    pub fn close(&mut self, handle: u64) -> Result<(), Error> {
        let endpoint = self
            .endpoints
            .iter_mut()
            .find(|endpoint| endpoint.handle == handle && handle != 0)
            .ok_or(Error::InvalidUdpEndpoint)?;
        *endpoint = UdpEndpoint::EMPTY;
        Ok(())
    }

    pub fn local_port(&self, handle: u64) -> Result<u16, Error> {
        self.endpoints
            .iter()
            .find(|endpoint| endpoint.handle == handle && handle != 0)
            .map(|endpoint| endpoint.port)
            .ok_or(Error::InvalidUdpEndpoint)
    }

    pub fn receive(&mut self, handle: u64) -> Result<Option<ReceivedUdpDatagram>, Error> {
        let endpoint = self
            .endpoints
            .iter_mut()
            .find(|endpoint| endpoint.handle == handle && handle != 0)
            .ok_or(Error::InvalidUdpEndpoint)?;
        if endpoint.length == 0 {
            return Ok(None);
        }
        let message = endpoint.messages[endpoint.head].take();
        endpoint.head = (endpoint.head + 1) % UDP_RECEIVE_QUEUE_CAPACITY;
        endpoint.length -= 1;
        Ok(message)
    }

    pub fn dispatch(
        &mut self,
        source_ip: [u8; 4],
        datagram: &UdpDatagram<'_>,
    ) -> UdpDispatchResult {
        let Some(endpoint) = self
            .endpoints
            .iter_mut()
            .find(|endpoint| endpoint.handle != 0 && endpoint.port == datagram.destination_port)
        else {
            return UdpDispatchResult::NoEndpoint;
        };
        if datagram.payload.len() > UDP_MAX_PAYLOAD_LENGTH {
            return UdpDispatchResult::PayloadTooLarge;
        }
        if endpoint.length == UDP_RECEIVE_QUEUE_CAPACITY {
            return UdpDispatchResult::QueueFull;
        }

        let mut message = ReceivedUdpDatagram::EMPTY;
        message.source_ip = source_ip;
        message.source_port = datagram.source_port;
        message.destination_port = datagram.destination_port;
        message.payload[..datagram.payload.len()].copy_from_slice(datagram.payload);
        message.payload_length = datagram.payload.len();
        endpoint.messages[endpoint.tail] = Some(message);
        endpoint.tail = (endpoint.tail + 1) % UDP_RECEIVE_QUEUE_CAPACITY;
        endpoint.length += 1;
        UdpDispatchResult::Delivered
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UdpSocketError {
    InvalidOwner,
    InvalidHandle,
    TableFull,
    AlreadyBound,
    NotBound,
}

#[derive(Clone, Copy)]
struct UdpSocketRecord {
    handle: u64,
    owner: u64,
    endpoint_handle: u64,
}

impl UdpSocketRecord {
    const EMPTY: Self = Self {
        handle: 0,
        owner: 0,
        endpoint_handle: 0,
    };
}

pub struct UdpSocketTable {
    sockets: [UdpSocketRecord; UDP_ENDPOINT_CAPACITY],
    next_handle: u64,
}

impl UdpSocketTable {
    pub const fn new() -> Self {
        Self {
            sockets: [UdpSocketRecord::EMPTY; UDP_ENDPOINT_CAPACITY],
            next_handle: 1,
        }
    }

    pub fn open(&mut self, owner: u64) -> Result<u64, UdpSocketError> {
        if owner == 0 {
            return Err(UdpSocketError::InvalidOwner);
        }
        let Some(slot) = self.sockets.iter_mut().find(|socket| socket.handle == 0) else {
            return Err(UdpSocketError::TableFull);
        };
        let handle = self.next_handle;
        self.next_handle = handle.checked_add(1).ok_or(UdpSocketError::TableFull)?;
        *slot = UdpSocketRecord {
            handle,
            owner,
            endpoint_handle: 0,
        };
        Ok(handle)
    }

    pub fn bind(
        &mut self,
        owner: u64,
        handle: u64,
        endpoint_handle: u64,
    ) -> Result<(), UdpSocketError> {
        if endpoint_handle == 0 {
            return Err(UdpSocketError::NotBound);
        }
        let socket = self.socket_mut(owner, handle)?;
        if socket.endpoint_handle != 0 {
            return Err(UdpSocketError::AlreadyBound);
        }
        socket.endpoint_handle = endpoint_handle;
        Ok(())
    }

    pub fn endpoint(&self, owner: u64, handle: u64) -> Result<u64, UdpSocketError> {
        let socket = self.socket(owner, handle)?;
        if socket.endpoint_handle == 0 {
            return Err(UdpSocketError::NotBound);
        }
        Ok(socket.endpoint_handle)
    }

    pub fn close(&mut self, owner: u64, handle: u64) -> Result<Option<u64>, UdpSocketError> {
        let socket = self.socket_mut(owner, handle)?;
        let endpoint_handle = (socket.endpoint_handle != 0).then_some(socket.endpoint_handle);
        *socket = UdpSocketRecord::EMPTY;
        Ok(endpoint_handle)
    }

    pub fn close_process(&mut self, owner: u64) -> [Option<u64>; UDP_ENDPOINT_CAPACITY] {
        let mut endpoints = [None; UDP_ENDPOINT_CAPACITY];
        let mut count = 0;
        for socket in &mut self.sockets {
            if socket.handle != 0 && socket.owner == owner {
                if socket.endpoint_handle != 0 {
                    endpoints[count] = Some(socket.endpoint_handle);
                    count += 1;
                }
                *socket = UdpSocketRecord::EMPTY;
            }
        }
        endpoints
    }

    fn socket(&self, owner: u64, handle: u64) -> Result<&UdpSocketRecord, UdpSocketError> {
        self.sockets
            .iter()
            .find(|socket| socket.handle == handle && socket.owner == owner && handle != 0)
            .ok_or(UdpSocketError::InvalidHandle)
    }

    fn socket_mut(
        &mut self,
        owner: u64,
        handle: u64,
    ) -> Result<&mut UdpSocketRecord, UdpSocketError> {
        self.sockets
            .iter_mut()
            .find(|socket| socket.handle == handle && socket.owner == owner && handle != 0)
            .ok_or(UdpSocketError::InvalidHandle)
    }
}

impl Default for UdpSocketTable {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for UdpEndpointTable {
    fn default() -> Self {
        Self::new()
    }
}

pub fn parse_udp_datagram<'a>(packet: &Ipv4Packet<'a>) -> Result<UdpDatagram<'a>, Error> {
    if packet.protocol != 17 {
        return Err(Error::UnsupportedIpv4Protocol);
    }
    if packet.payload.len() < UDP_HEADER_LENGTH {
        return Err(Error::InvalidUdpLength);
    }

    let length = usize::from(read_u16(packet.payload, 4));
    if length != packet.payload.len() || length < UDP_HEADER_LENGTH {
        return Err(Error::InvalidUdpLength);
    }

    let checksum_field = read_u16(packet.payload, 6);
    if checksum_field != 0 && !udp_checksum_is_valid(packet, &packet.payload[..length]) {
        return Err(Error::InvalidUdpChecksum);
    }

    Ok(UdpDatagram {
        source_port: read_u16(packet.payload, 0),
        destination_port: read_u16(packet.payload, 2),
        payload: &packet.payload[UDP_HEADER_LENGTH..length],
    })
}

pub fn build_udp_ipv4_frame(
    output: &mut [u8],
    source_mac: [u8; 6],
    destination_mac: [u8; 6],
    source_ip: [u8; 4],
    destination_ip: [u8; 4],
    source_port: u16,
    destination_port: u16,
    payload: &[u8],
) -> Result<usize, Error> {
    let udp_length = UDP_HEADER_LENGTH
        .checked_add(payload.len())
        .ok_or(Error::PacketTooLarge)?;
    let ip_length = IPV4_MIN_HEADER_LENGTH
        .checked_add(udp_length)
        .ok_or(Error::PacketTooLarge)?;
    if ip_length > IPV4_MAX_PACKET_LENGTH || udp_length > usize::from(u16::MAX) {
        return Err(Error::PacketTooLarge);
    }

    let frame_length = ETHERNET_HEADER_LENGTH
        .checked_add(ip_length)
        .ok_or(Error::PacketTooLarge)?
        .max(ETHERNET_MIN_FRAME_LENGTH);
    if output.len() < frame_length {
        return Err(Error::OutputTooSmall);
    }
    output[..frame_length].fill(0);
    output[..6].copy_from_slice(&destination_mac);
    output[6..12].copy_from_slice(&source_mac);
    write_u16(output, 12, 0x0800);

    let ip = &mut output[ETHERNET_HEADER_LENGTH..ETHERNET_HEADER_LENGTH + ip_length];
    ip[0] = 0x45;
    write_u16(ip, 2, ip_length as u16);
    write_u16(ip, 4, 1);
    write_u16(ip, 6, 0x4000);
    ip[8] = 64;
    ip[9] = 17;
    ip[12..16].copy_from_slice(&source_ip);
    ip[16..20].copy_from_slice(&destination_ip);
    let ip_checksum = checksum(&ip[..IPV4_MIN_HEADER_LENGTH]);
    write_u16(ip, 10, ip_checksum);

    let udp = &mut ip[IPV4_MIN_HEADER_LENGTH..];
    write_u16(udp, 0, source_port);
    write_u16(udp, 2, destination_port);
    write_u16(udp, 4, udp_length as u16);
    udp[UDP_HEADER_LENGTH..].copy_from_slice(payload);
    let udp_checksum = calculate_udp_checksum(source_ip, destination_ip, udp);
    write_u16(
        udp,
        6,
        if udp_checksum == 0 {
            u16::MAX
        } else {
            udp_checksum
        },
    );
    Ok(frame_length)
}

fn udp_checksum_is_valid(packet: &Ipv4Packet<'_>, udp: &[u8]) -> bool {
    let mut sum = 0u32;
    sum = add_words(sum, &packet.source);
    sum = add_words(sum, &packet.destination);
    sum += u32::from(17u16);
    sum += udp.len() as u32;
    sum = add_words(sum, udp);
    fold_sum(sum) == u16::MAX
}

fn calculate_udp_checksum(source: [u8; 4], destination: [u8; 4], udp: &[u8]) -> u16 {
    let mut sum = 0u32;
    sum = add_words(sum, &source);
    sum = add_words(sum, &destination);
    sum += u32::from(17u16);
    sum += udp.len() as u32;
    sum = add_words(sum, udp);
    !fold_sum(sum)
}
