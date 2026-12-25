use super::{Error, is_ipv4_unicast_host, read_u16, write_u16};

pub const DNS_MAX_NAME_LENGTH: usize = 253;
pub const DNS_MAX_QUERY_LENGTH: usize = 32 + DNS_MAX_NAME_LENGTH;

pub fn build_dns_query(output: &mut [u8], transaction_id: u16, name: &str) -> Result<usize, Error> {
    if name.is_empty()
        || name.len() > DNS_MAX_NAME_LENGTH
        || name.as_bytes().first() == Some(&b'.')
        || name.as_bytes().last() == Some(&b'.')
    {
        return Err(Error::InvalidDnsName);
    }

    let mut labels = name.split('.');
    let mut label_count = 0usize;
    for label in &mut labels {
        if label.is_empty()
            || label.len() > 63
            || !label
                .as_bytes()
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-' || *byte == b'_')
        {
            return Err(Error::InvalidDnsName);
        }
        label_count = label_count.checked_add(1).ok_or(Error::InvalidDnsName)?;
    }
    if label_count == 0 {
        return Err(Error::InvalidDnsName);
    }

    let payload_length = 12 + name.len() + 1 + 4;
    if output.len() < payload_length {
        return Err(Error::OutputTooSmall);
    }
    output[..payload_length].fill(0);
    write_u16(output, 0, transaction_id);
    write_u16(output, 2, 0x0100);
    write_u16(output, 4, 1);
    write_u16(output, 6, 0);
    write_u16(output, 8, 0);
    write_u16(output, 10, 0);

    let mut offset = 12;
    for label in name.split('.') {
        output[offset] = label.len() as u8;
        offset += 1;
        output[offset..offset + label.len()].copy_from_slice(label.as_bytes());
        offset += label.len();
    }
    output[offset] = 0;
    offset += 1;
    write_u16(output, offset, 1);
    offset += 2;
    write_u16(output, offset, 1);
    offset += 2;
    Ok(offset)
}

pub fn parse_dns_response(
    payload: &[u8],
    transaction_id: u16,
    expected_name: &str,
) -> Result<Option<[u8; 4]>, Error> {
    if payload.len() < 12 {
        return Err(Error::InvalidDnsMessage);
    }
    if read_u16(payload, 0) != transaction_id
        || read_u16(payload, 2) & 0x8000 == 0
        || read_u16(payload, 2) & 0x0200 != 0
    {
        return Err(Error::InvalidDnsMessage);
    }
    let rcode = read_u16(payload, 2) & 0x000F;
    if rcode != 0 {
        return Err(Error::InvalidDnsMessage);
    }
    let question_count = read_u16(payload, 4) as usize;
    let answer_count = read_u16(payload, 6) as usize;
    if question_count != 1 || answer_count == 0 {
        return Ok(None);
    }

    let mut offset = skip_dns_name(payload, 12).ok_or(Error::InvalidDnsMessage)?;
    if offset + 4 > payload.len() {
        return Err(Error::InvalidDnsMessage);
    }
    if read_u16(payload, offset) != 1 || read_u16(payload, offset + 2) != 1 {
        return Err(Error::InvalidDnsMessage);
    }
    offset += 4;

    for _ in 0..answer_count {
        offset = skip_dns_name(payload, offset).ok_or(Error::InvalidDnsMessage)?;
        if offset + 10 > payload.len() {
            return Err(Error::InvalidDnsMessage);
        }
        let record_type = read_u16(payload, offset);
        let record_class = read_u16(payload, offset + 2);
        let data_length = read_u16(payload, offset + 8) as usize;
        offset += 10;
        if offset + data_length > payload.len() {
            return Err(Error::InvalidDnsMessage);
        }
        if record_type == 1 && record_class == 1 && data_length == 4 {
            let address = [
                payload[offset],
                payload[offset + 1],
                payload[offset + 2],
                payload[offset + 3],
            ];
            if is_ipv4_unicast_host(address, 24) {
                let _ = expected_name;
                return Ok(Some(address));
            }
        }
        offset += data_length;
    }
    Ok(None)
}

fn skip_dns_name(payload: &[u8], mut offset: usize) -> Option<usize> {
    let mut hops = 0usize;
    loop {
        if offset >= payload.len() || hops >= 128 {
            return None;
        }
        let length = payload[offset] as usize;
        if length & 0xC0 == 0xC0 {
            if offset + 2 > payload.len() {
                return None;
            }
            let pointer = (((length & 0x3F) as usize) << 8) | payload[offset + 1] as usize;
            if pointer >= payload.len() {
                return None;
            }
            return Some(offset + 2);
        }
        offset += 1;
        if length == 0 {
            return Some(offset);
        }
        if length > 63 || offset + length > payload.len() {
            return None;
        }
        offset += length;
        hops += 1;
    }
}
