use super::{Certificate, DnsName, Error, MAX_DER_LENGTH, MAX_DNS_NAMES};

#[derive(Clone, Copy, Debug)]
pub(super) struct DerElement<'a> {
    pub(super) tag: u8,
    pub(super) value: &'a [u8],
    pub(super) rest: &'a [u8],
}

pub fn parse_der_certificate(der: &[u8]) -> Result<Certificate<'_>, Error> {
    if der.is_empty() || der.len() > MAX_DER_LENGTH {
        return Err(Error::InvalidLength);
    }
    let certificate = read_element(der).ok_or(Error::InvalidDer)?;
    if certificate.tag != 0x30 || !certificate.rest.is_empty() {
        return Err(Error::InvalidDer);
    }

    let tbs = read_element(certificate.value).ok_or(Error::Truncated)?;
    if tbs.tag != 0x30 {
        return Err(Error::InvalidDer);
    }
    let signature_algorithm = read_element(tbs.rest).ok_or(Error::Truncated)?;
    if signature_algorithm.tag != 0x30 {
        return Err(Error::InvalidDer);
    }
    let signature = read_element(signature_algorithm.rest).ok_or(Error::Truncated)?;
    if signature.tag != 0x03 || !signature.rest.is_empty() {
        return Err(Error::InvalidDer);
    }
    let signature_algorithm_oid = read_element(signature_algorithm.value)
        .ok_or(Error::Truncated)?
        .value;
    let signature_value = signature
        .value
        .strip_prefix(&[0])
        .unwrap_or(signature.value);
    let tbs_full_length = certificate.value.len() - tbs.rest.len();
    let tbs_der = &certificate.value[..tbs_full_length];

    let mut tbs_rest = tbs.value;
    let possible_version = read_element(tbs_rest).ok_or(Error::Truncated)?;
    if possible_version.tag == 0xA0 {
        tbs_rest = possible_version.rest;
    }

    let serial = read_element(tbs_rest).ok_or(Error::Truncated)?;
    if serial.tag != 0x02 {
        return Err(Error::InvalidDer);
    }
    tbs_rest = serial.rest;
    let tbs_signature = read_element(tbs_rest).ok_or(Error::Truncated)?;
    if tbs_signature.tag != 0x30 {
        return Err(Error::InvalidDer);
    }
    tbs_rest = tbs_signature.rest;

    let issuer = read_element(tbs_rest).ok_or(Error::Truncated)?;
    if issuer.tag != 0x30 {
        return Err(Error::InvalidDer);
    }
    tbs_rest = issuer.rest;
    let validity = read_element(tbs_rest).ok_or(Error::Truncated)?;
    if validity.tag != 0x30 {
        return Err(Error::InvalidDer);
    }
    tbs_rest = validity.rest;
    let subject = read_element(tbs_rest).ok_or(Error::Truncated)?;
    if subject.tag != 0x30 {
        return Err(Error::InvalidDer);
    }
    tbs_rest = subject.rest;

    let spki = read_element(tbs_rest).ok_or(Error::Truncated)?;
    if spki.tag != 0x30 {
        return Err(Error::InvalidDer);
    }
    let spki_full = &tbs_rest[..tbs_rest.len() - spki.rest.len()];
    tbs_rest = spki.rest;

    let (not_before, not_after) = parse_validity(validity.value)?;
    let dns_names = parse_dns_sans(tbs_rest);

    Ok(Certificate {
        der,
        tbs_der,
        spki: spki_full,
        signature_algorithm: signature_algorithm_oid,
        signature: signature_value,
        issuer: issuer.value,
        subject: subject.value,
        not_before,
        not_after,
        dns_names,
    })
}

fn parse_validity(validity: &[u8]) -> Result<(u64, u64), Error> {
    let not_before = read_element(validity).ok_or(Error::Truncated)?;
    let not_after = read_element(not_before.rest).ok_or(Error::Truncated)?;
    if !not_after.rest.is_empty() {
        return Err(Error::InvalidDer);
    }
    let before = parse_time(not_before.value, not_before.tag)?;
    let after = parse_time(not_after.value, not_after.tag)?;
    if after < before {
        return Err(Error::InvalidDer);
    }
    Ok((before, after))
}

pub(super) fn parse_time(bytes: &[u8], tag: u8) -> Result<u64, Error> {
    let year_digits = match tag {
        0x17 => 2,
        0x18 => 4,
        _ => return Err(Error::InvalidDer),
    };
    let required = year_digits + 10;
    if bytes.len() < required || bytes.last() != Some(&b'Z') {
        return Err(Error::InvalidDer);
    }
    let year = if year_digits == 2 {
        let short = parse_two_digits(&bytes[..2])?;
        if short >= 50 {
            1900 + short
        } else {
            2000 + short
        }
    } else {
        parse_four_digits(&bytes[..4])?
    };
    let month = parse_two_digits(&bytes[year_digits..year_digits + 2])?;
    let day = parse_two_digits(&bytes[year_digits + 2..year_digits + 4])?;
    let hour = parse_two_digits(&bytes[year_digits + 4..year_digits + 6])?;
    let minute = parse_two_digits(&bytes[year_digits + 6..year_digits + 8])?;
    let second = parse_two_digits(&bytes[year_digits + 8..year_digits + 10])?;
    civil_to_unix(year as i32, month, day, hour, minute, second)
}

fn parse_two_digits(bytes: &[u8]) -> Result<u32, Error> {
    if bytes.len() != 2 || !bytes.iter().all(u8::is_ascii_digit) {
        return Err(Error::InvalidDer);
    }
    Ok(u32::from(bytes[0] - b'0') * 10 + u32::from(bytes[1] - b'0'))
}

fn parse_four_digits(bytes: &[u8]) -> Result<u32, Error> {
    if bytes.len() != 4 {
        return Err(Error::InvalidDer);
    }
    let mut value = 0u32;
    for byte in bytes {
        if !byte.is_ascii_digit() {
            return Err(Error::InvalidDer);
        }
        value = value
            .checked_mul(10)
            .and_then(|v| v.checked_add(u32::from(*byte - b'0')))
            .ok_or(Error::InvalidDer)?;
    }
    Ok(value)
}

fn civil_to_unix(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Result<u64, Error> {
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return Err(Error::InvalidDer);
    }
    let mut days = 0i64;
    for current in 1970..year {
        days += if leap_year(current) { 366 } else { 365 };
    }
    for month_before in 1..month {
        days += days_in_month(year, month_before);
    }
    days += i64::from(day - 1);
    let seconds = days
        .checked_mul(86400)
        .and_then(|value| value.checked_add(i64::from(hour * 3600 + minute * 60 + second)))
        .ok_or(Error::InvalidDer)?;
    u64::try_from(seconds).map_err(|_| Error::InvalidDer)
}

fn leap_year(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_month(year: i32, month: u32) -> i64 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if leap_year(year) => 29,
        2 => 28,
        _ => 31,
    }
}

fn parse_dns_sans(mut rest: &[u8]) -> [Option<DnsName<'_>>; MAX_DNS_NAMES] {
    let mut names = [None; MAX_DNS_NAMES];
    let mut name_count = 0;
    while !rest.is_empty() {
        let Some(element) = read_element(rest) else {
            break;
        };
        rest = element.rest;
        if element.tag != 0xA3 {
            continue;
        }
        let Some(extension_sequence) = read_element(element.value) else {
            continue;
        };
        if extension_sequence.tag != 0x30 {
            continue;
        }
        let mut extensions = extension_sequence.value;
        while !extensions.is_empty() {
            let Some(extension) = read_element(extensions) else {
                break;
            };
            extensions = extension.rest;
            if extension.tag != 0x30 {
                continue;
            }
            let Some(oid) = read_element(extension.value) else {
                continue;
            };
            if oid.tag != 0x06 || !oid.value.starts_with(&[0x55, 0x1D, 0x11]) {
                continue;
            }
            let Some(mut tail) = read_optional_element(oid.rest) else {
                continue;
            };
            if tail.tag == 0x01 {
                tail = match read_element(tail.rest) {
                    Some(value) => value,
                    None => continue,
                };
            }
            if tail.tag != 0x04 {
                continue;
            }
            let Some(san_sequence) = read_element(tail.value) else {
                continue;
            };
            if san_sequence.tag != 0x30 {
                continue;
            }
            let mut san_rest = san_sequence.value;
            while !san_rest.is_empty() && name_count < MAX_DNS_NAMES {
                let Some(san) = read_element(san_rest) else {
                    break;
                };
                san_rest = san.rest;
                if san.tag == 0x82 && valid_dns_name(san.value) {
                    names[name_count] = Some(DnsName { bytes: san.value });
                    name_count += 1;
                }
            }
        }
    }
    names
}

fn read_optional_element(bytes: &[u8]) -> Option<DerElement<'_>> {
    read_element(bytes)
}

pub(super) fn read_element(bytes: &[u8]) -> Option<DerElement<'_>> {
    let (&tag, rest) = bytes.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let (&first_length, mut rest) = rest.split_first()?;
    let (length, rest) = if first_length & 0x80 == 0 {
        (usize::from(first_length), rest)
    } else {
        let count = usize::from(first_length & 0x7F);
        if count == 0 || count > core::mem::size_of::<usize>() || rest.len() < count {
            return None;
        }
        let mut length = 0usize;
        for byte in rest.iter().take(count) {
            length = length.checked_mul(256)?.checked_add(usize::from(*byte))?;
        }
        rest = &rest[count..];
        (length, rest)
    };
    if length > rest.len() {
        return None;
    }
    let (value, rest) = rest.split_at(length);
    Some(DerElement { tag, value, rest })
}

fn valid_dns_name(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= 253
        && name
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'.' | b'*'))
}
