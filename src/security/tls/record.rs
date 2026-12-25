pub const TLS_RECORD_HEADER_LENGTH: usize = 5;
pub const TLS_MAX_PLAINTEXT_LENGTH: usize = 16384;
pub const TLS_MAX_CIPHERTEXT_LENGTH: usize = TLS_MAX_PLAINTEXT_LENGTH + 256;
pub const TLS_MAX_RECORD_LENGTH: usize = TLS_MAX_PLAINTEXT_LENGTH + 256;

pub const TLS_CONTENT_CHANGE_CIPHER_SPEC: u8 = 20;
pub const TLS_CONTENT_ALERT: u8 = 21;
pub const TLS_CONTENT_HANDSHAKE: u8 = 22;
pub const TLS_CONTENT_APPLICATION_DATA: u8 = 23;

pub const TLS_VERSION_1_2: u16 = 0x0303;
pub const TLS_VERSION_1_3: u16 = 0x0304;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Truncated,
    InvalidLength,
    InvalidLegacyVersion,
    UnsupportedContentType,
    InvalidAlert,
    AuthenticationFailed,
    SequenceLimit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Record<'a> {
    pub content_type: u8,
    pub legacy_version: u16,
    pub fragment: &'a [u8],
}

pub fn parse_record(input: &[u8]) -> Result<(Record<'_>, &[u8]), Error> {
    if input.len() < TLS_RECORD_HEADER_LENGTH {
        return Err(Error::Truncated);
    }
    let content_type = input[0];
    let legacy_version = u16::from_be_bytes([input[1], input[2]]);
    let fragment_length = usize::from(u16::from_be_bytes([input[3], input[4]]));
    if legacy_version != TLS_VERSION_1_2 {
        return Err(Error::InvalidLegacyVersion);
    }
    if !matches!(
        content_type,
        TLS_CONTENT_CHANGE_CIPHER_SPEC
            | TLS_CONTENT_ALERT
            | TLS_CONTENT_HANDSHAKE
            | TLS_CONTENT_APPLICATION_DATA
    ) {
        return Err(Error::UnsupportedContentType);
    }
    if fragment_length > TLS_MAX_RECORD_LENGTH {
        return Err(Error::InvalidLength);
    }
    if input.len() < TLS_RECORD_HEADER_LENGTH + fragment_length {
        return Err(Error::Truncated);
    }
    let end = TLS_RECORD_HEADER_LENGTH + fragment_length;
    Ok((
        Record {
            content_type,
            legacy_version,
            fragment: &input[TLS_RECORD_HEADER_LENGTH..end],
        },
        &input[end..],
    ))
}

pub fn parse_alert(fragment: &[u8]) -> Result<(u8, u8), Error> {
    if fragment.len() != 2 {
        return Err(Error::InvalidAlert);
    }
    let level = fragment[0];
    if level != 1 && level != 2 {
        return Err(Error::InvalidAlert);
    }
    Ok((level, fragment[1]))
}

pub fn build_record(content_type: u8, fragment: &[u8], output: &mut [u8]) -> Result<usize, Error> {
    if fragment.len() > TLS_MAX_PLAINTEXT_LENGTH
        || output.len() < TLS_RECORD_HEADER_LENGTH + fragment.len()
    {
        return Err(Error::InvalidLength);
    }
    if !matches!(
        content_type,
        TLS_CONTENT_CHANGE_CIPHER_SPEC
            | TLS_CONTENT_ALERT
            | TLS_CONTENT_HANDSHAKE
            | TLS_CONTENT_APPLICATION_DATA
    ) {
        return Err(Error::UnsupportedContentType);
    }
    output[0] = content_type;
    output[1..3].copy_from_slice(&TLS_VERSION_1_2.to_be_bytes());
    output[3..5].copy_from_slice(&(fragment.len() as u16).to_be_bytes());
    output[TLS_RECORD_HEADER_LENGTH..TLS_RECORD_HEADER_LENGTH + fragment.len()]
        .copy_from_slice(fragment);
    Ok(TLS_RECORD_HEADER_LENGTH + fragment.len())
}

pub const TLS_HANDSHAKE_CLIENT_HELLO: u8 = 1;
pub const TLS_HANDSHAKE_SERVER_HELLO: u8 = 2;
pub const TLS_HANDSHAKE_ENCRYPTED_EXTENSIONS: u8 = 8;
pub const TLS_HANDSHAKE_CERTIFICATE: u8 = 11;
pub const TLS_HANDSHAKE_CERTIFICATE_VERIFY: u8 = 15;
pub const TLS_HANDSHAKE_FINISHED: u8 = 20;
pub const TLS_HANDSHAKE_KEY_UPDATE: u8 = 24;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandshakeMessage<'a> {
    pub kind: u8,
    pub body: &'a [u8],
}

pub fn parse_handshake(input: &[u8]) -> Result<(HandshakeMessage<'_>, &[u8]), Error> {
    if input.len() < 4 {
        return Err(Error::Truncated);
    }
    let kind = input[0];
    let length =
        (usize::from(input[1]) << 16) | (usize::from(input[2]) << 8) | usize::from(input[3]);
    if length > TLS_MAX_PLAINTEXT_LENGTH {
        return Err(Error::InvalidLength);
    }
    if input.len() < 4 + length {
        return Err(Error::Truncated);
    }
    let end = 4 + length;
    Ok((
        HandshakeMessage {
            kind,
            body: &input[4..end],
        },
        &input[end..],
    ))
}

pub fn build_handshake(kind: u8, body: &[u8], output: &mut [u8]) -> Result<usize, Error> {
    if body.len() > TLS_MAX_PLAINTEXT_LENGTH || output.len() < 4 + body.len() {
        return Err(Error::InvalidLength);
    }
    output[0] = kind;
    output[1] = ((body.len() >> 16) & 0xFF) as u8;
    output[2] = ((body.len() >> 8) & 0xFF) as u8;
    output[3] = (body.len() & 0xFF) as u8;
    output[4..4 + body.len()].copy_from_slice(body);
    Ok(4 + body.len())
}
