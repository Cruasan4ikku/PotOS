use super::{ETHERNET_HEADER_LENGTH, Error, read_u16};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EthernetFrame<'a> {
    pub destination: [u8; 6],
    pub source: [u8; 6],
    pub ether_type: u16,
    pub payload: &'a [u8],
}

pub fn parse_ethernet_frame(frame: &[u8]) -> Result<EthernetFrame<'_>, Error> {
    if frame.len() < ETHERNET_HEADER_LENGTH {
        return Err(Error::TruncatedEthernetFrame);
    }

    let mut destination = [0; 6];
    let mut source = [0; 6];
    destination.copy_from_slice(&frame[..6]);
    source.copy_from_slice(&frame[6..12]);
    Ok(EthernetFrame {
        destination,
        source,
        ether_type: read_u16(frame, 12),
        payload: &frame[ETHERNET_HEADER_LENGTH..],
    })
}
