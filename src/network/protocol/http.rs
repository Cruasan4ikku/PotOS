use super::Error;

pub const HTTP_MAX_RESPONSE_LENGTH: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HttpResponse<'a> {
    pub status: u16,
    pub body: &'a [u8],
}

pub fn parse_http_response(response: &[u8]) -> Result<HttpResponse<'_>, Error> {
    if response.len() > HTTP_MAX_RESPONSE_LENGTH {
        return Err(Error::PacketTooLarge);
    }
    let header_end = find_bytes(response, b"\r\n\r\n").ok_or(Error::InvalidHttpMessage)?;
    let status_line_end = find_bytes(response, b"\r\n").ok_or(Error::InvalidHttpMessage)?;
    let status_line = &response[..status_line_end];
    if !status_line.starts_with(b"HTTP/1.") {
        return Err(Error::InvalidHttpMessage);
    }
    let mut fields = status_line.split(|byte| *byte == b' ');
    let _protocol = fields.next();
    let status_bytes = fields.next().ok_or(Error::InvalidHttpMessage)?;
    let status = parse_decimal_u16(status_bytes).ok_or(Error::InvalidHttpMessage)?;

    let mut content_length = None;
    let mut offset = status_line_end + 2;
    while offset < header_end {
        let line_end = find_bytes(&response[offset..header_end], b"\r\n")
            .map(|end| offset + end)
            .unwrap_or(header_end);
        let line = &response[offset..line_end];
        if let Some(colon) = line.iter().position(|byte| *byte == b':') {
            if line[..colon].eq_ignore_ascii_case(b"Content-Length") {
                let value = &line[colon + 1..];
                let value = trim_ascii_whitespace(value);
                content_length = parse_decimal_usize(value);
            }
        }
        offset = line_end + 2;
    }

    let body = &response[header_end + 4..];
    if let Some(length) = content_length {
        if length > HTTP_MAX_RESPONSE_LENGTH || body.len() > length {
            return Err(Error::PacketTooLarge);
        }
    }
    Ok(HttpResponse { status, body })
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn trim_ascii_whitespace(mut bytes: &[u8]) -> &[u8] {
    while bytes.first().is_some_and(|byte| byte.is_ascii_whitespace()) {
        bytes = &bytes[1..];
    }
    while bytes.last().is_some_and(|byte| byte.is_ascii_whitespace()) {
        bytes = &bytes[..bytes.len() - 1];
    }
    bytes
}

fn parse_decimal_u16(bytes: &[u8]) -> Option<u16> {
    if bytes.is_empty() {
        return None;
    }
    let mut value = 0u16;
    for byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value
            .checked_mul(10)?
            .checked_add(u16::from(*byte - b'0'))?;
    }
    Some(value)
}

fn parse_decimal_usize(bytes: &[u8]) -> Option<usize> {
    if bytes.is_empty() {
        return None;
    }
    let mut value = 0usize;
    for byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value
            .checked_mul(10)?
            .checked_add(usize::from(*byte - b'0'))?;
    }
    Some(value)
}
