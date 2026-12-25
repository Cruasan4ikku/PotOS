use super::{Error, IPV4_MAX_PACKET_LENGTH, IPV4_MIN_HEADER_LENGTH, checksum, read_u16};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ipv4Packet<'a> {
    pub source: [u8; 4],
    pub destination: [u8; 4],
    pub protocol: u8,
    pub payload: &'a [u8],
}

pub fn parse_ipv4_packet(packet: &[u8]) -> Result<Ipv4Packet<'_>, Error> {
    if packet.len() < IPV4_MIN_HEADER_LENGTH {
        return Err(Error::InvalidIpv4TotalLength);
    }
    if packet[0] >> 4 != 4 {
        return Err(Error::InvalidIpv4Version);
    }

    let header_length = usize::from(packet[0] & 0x0F) * 4;
    if !(IPV4_MIN_HEADER_LENGTH..=60).contains(&header_length) {
        return Err(Error::InvalidIpv4HeaderLength);
    }

    let total_length = usize::from(read_u16(packet, 2));
    if total_length < header_length || total_length > packet.len() {
        return Err(Error::InvalidIpv4TotalLength);
    }
    if total_length > IPV4_MAX_PACKET_LENGTH {
        return Err(Error::PacketTooLarge);
    }
    if checksum(&packet[..header_length]) != 0 {
        return Err(Error::InvalidIpv4Checksum);
    }
    if read_u16(packet, 6) & 0x3FFF != 0 {
        return Err(Error::FragmentedIpv4Packet);
    }

    let mut source = [0; 4];
    let mut destination = [0; 4];
    source.copy_from_slice(&packet[12..16]);
    destination.copy_from_slice(&packet[16..20]);
    Ok(Ipv4Packet {
        source,
        destination,
        protocol: packet[9],
        payload: &packet[header_length..total_length],
    })
}
