use super::{Error, Ipv4Config, build_udp_ipv4_frame, is_ipv4_unicast};

pub(super) const DHCP_FIXED_LENGTH: usize = 240;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DhcpMessageType {
    Discover,
    Offer,
    Request,
    Ack,
    Nak,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DhcpMessage {
    pub message_type: DhcpMessageType,
    pub offered_address: [u8; 4],
    pub subnet_mask: Option<[u8; 4]>,
    pub router: Option<[u8; 4]>,
    pub server_identifier: Option<[u8; 4]>,
}

impl DhcpMessage {
    pub fn configuration(&self) -> Result<Ipv4Config, Error> {
        let address = self.offered_address;
        let prefix_length = self
            .subnet_mask
            .and_then(prefix_length_from_mask)
            .ok_or(Error::InvalidDhcpOptions)?;
        let gateway = self.router.ok_or(Error::InvalidDhcpOptions)?;
        Ipv4Config::new(address, prefix_length, gateway)
    }
}

pub fn build_dhcp_discover_frame(
    output: &mut [u8],
    transaction_id: u32,
    client_mac: [u8; 6],
) -> Result<usize, Error> {
    build_dhcp_frame(output, transaction_id, client_mac, 1, None, None)
}

pub fn build_dhcp_request_frame(
    output: &mut [u8],
    transaction_id: u32,
    client_mac: [u8; 6],
    offered_address: [u8; 4],
    server_identifier: [u8; 4],
) -> Result<usize, Error> {
    if !is_ipv4_unicast(offered_address) || !is_ipv4_unicast(server_identifier) {
        return Err(Error::InvalidDhcpOptions);
    }
    build_dhcp_frame(
        output,
        transaction_id,
        client_mac,
        3,
        Some(offered_address),
        Some(server_identifier),
    )
}

fn build_dhcp_frame(
    output: &mut [u8],
    transaction_id: u32,
    client_mac: [u8; 6],
    message_type: u8,
    requested_address: Option<[u8; 4]>,
    server_identifier: Option<[u8; 4]>,
) -> Result<usize, Error> {
    let mut payload = [0; DHCP_FIXED_LENGTH + 32];
    payload[0] = 1;
    payload[1] = 1;
    payload[2] = 6;
    payload[4..8].copy_from_slice(&transaction_id.to_be_bytes());
    payload[10..12].copy_from_slice(&0x8000u16.to_be_bytes());
    payload[28..34].copy_from_slice(&client_mac);
    payload[236..240].copy_from_slice(&[99, 130, 83, 99]);

    let mut option_offset = DHCP_FIXED_LENGTH;
    payload[option_offset..option_offset + 3].copy_from_slice(&[53, 1, message_type]);
    option_offset += 3;
    payload[option_offset..option_offset + 9].copy_from_slice(&[
        61,
        7,
        1,
        client_mac[0],
        client_mac[1],
        client_mac[2],
        client_mac[3],
        client_mac[4],
        client_mac[5],
    ]);
    option_offset += 9;
    if let Some(address) = requested_address {
        payload[option_offset..option_offset + 6]
            .copy_from_slice(&[50, 4, address[0], address[1], address[2], address[3]]);
        option_offset += 6;
    }
    if let Some(server) = server_identifier {
        payload[option_offset..option_offset + 6]
            .copy_from_slice(&[54, 4, server[0], server[1], server[2], server[3]]);
        option_offset += 6;
    }
    payload[option_offset..option_offset + 6].copy_from_slice(&[55, 4, 1, 3, 6, 51]);
    option_offset += 6;
    payload[option_offset] = 255;
    option_offset += 1;

    build_udp_ipv4_frame(
        output,
        client_mac,
        [0xFF; 6],
        [0; 4],
        [0xFF; 4],
        68,
        67,
        &payload[..option_offset],
    )
}

pub fn parse_dhcp_message(
    payload: &[u8],
    transaction_id: u32,
    client_mac: [u8; 6],
) -> Result<DhcpMessage, Error> {
    if payload.len() < DHCP_FIXED_LENGTH
        || payload[0] != 2
        || payload[1] != 1
        || payload[2] != 6
        || payload[4..8] != transaction_id.to_be_bytes()
        || payload[28..34] != client_mac
        || payload[236..240] != [99, 130, 83, 99]
    {
        return Err(Error::InvalidDhcpMessage);
    }

    let mut offered_address = [0; 4];
    offered_address.copy_from_slice(&payload[16..20]);
    let mut message_type = None;
    let mut subnet_mask = None;
    let mut router = None;
    let mut server_identifier = None;
    let mut offset = DHCP_FIXED_LENGTH;
    let mut has_end_option = false;
    while offset < payload.len() {
        let option = payload[offset];
        offset += 1;
        if option == 0 {
            continue;
        }
        if option == 255 {
            has_end_option = true;
            break;
        }
        let length = *payload.get(offset).ok_or(Error::InvalidDhcpOptions)? as usize;
        offset += 1;
        let end = offset
            .checked_add(length)
            .filter(|end| *end <= payload.len())
            .ok_or(Error::InvalidDhcpOptions)?;
        let value = &payload[offset..end];
        match option {
            53 if length == 1 => {
                message_type = Some(match value[0] {
                    1 => DhcpMessageType::Discover,
                    2 => DhcpMessageType::Offer,
                    3 => DhcpMessageType::Request,
                    5 => DhcpMessageType::Ack,
                    6 => DhcpMessageType::Nak,
                    _ => return Err(Error::InvalidDhcpOptions),
                });
            }
            1 if length == 4 => {
                let mut mask = [0; 4];
                mask.copy_from_slice(value);
                subnet_mask = Some(mask);
            }
            3 if length >= 4 && length % 4 == 0 => {
                let mut address = [0; 4];
                address.copy_from_slice(&value[..4]);
                router = Some(address);
            }
            54 if length == 4 => {
                let mut address = [0; 4];
                address.copy_from_slice(value);
                server_identifier = Some(address);
            }
            1 | 3 | 53 | 54 => return Err(Error::InvalidDhcpOptions),
            _ => {}
        }
        offset = end;
    }
    if !has_end_option {
        return Err(Error::InvalidDhcpOptions);
    }

    Ok(DhcpMessage {
        message_type: message_type.ok_or(Error::InvalidDhcpOptions)?,
        offered_address,
        subnet_mask,
        router,
        server_identifier,
    })
}

fn prefix_length_from_mask(mask: [u8; 4]) -> Option<u8> {
    let bits = u32::from_be_bytes(mask);
    let prefix_length = bits.leading_ones() as u8;
    let expected_mask = if prefix_length == 0 {
        0
    } else {
        u32::MAX << (32 - prefix_length)
    };
    (bits == expected_mask && (1..=30).contains(&prefix_length)).then_some(prefix_length)
}
