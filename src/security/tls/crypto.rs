use super::*;

pub const TLS_SHA256_HASH_LENGTH: usize = 32;
pub const TLS_MAX_TRANSCRIPT_LENGTH: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HandshakeError {
    InvalidLength,
    InvalidKey,
    AuthenticationFailed,
    Unsupported,
}

#[derive(Clone)]
pub struct TranscriptSha256 {
    state: sha2::Sha256,
    length: usize,
}

impl TranscriptSha256 {
    pub fn new() -> Self {
        use sha2::Digest;
        Self {
            state: sha2::Sha256::new(),
            length: 0,
        }
    }

    pub fn update(&mut self, bytes: &[u8]) -> Result<(), HandshakeError> {
        use sha2::Digest;
        let length = self
            .length
            .checked_add(bytes.len())
            .ok_or(HandshakeError::InvalidLength)?;
        if length > TLS_MAX_TRANSCRIPT_LENGTH {
            return Err(HandshakeError::InvalidLength);
        }
        self.state.update(bytes);
        self.length = length;
        Ok(())
    }

    pub fn finish(&self) -> [u8; TLS_SHA256_HASH_LENGTH] {
        use sha2::Digest;
        let digest = self.state.clone().finalize();
        let mut output = [0; TLS_SHA256_HASH_LENGTH];
        output.copy_from_slice(&digest);
        output
    }
}

impl Default for TranscriptSha256 {
    fn default() -> Self {
        Self::new()
    }
}

pub fn hkdf_extract_sha256(
    salt: &[u8],
    ikm: &[u8],
    output: &mut [u8; TLS_SHA256_HASH_LENGTH],
) -> Result<(), HandshakeError> {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;

    let mut mac =
        <Hmac<Sha256> as Mac>::new_from_slice(salt).map_err(|_| HandshakeError::InvalidKey)?;
    mac.update(ikm);
    let result = mac.finalize().into_bytes();
    output.copy_from_slice(&result);
    Ok(())
}

pub fn hkdf_expand_label_sha256(
    secret: &[u8],
    label: &[u8],
    context: &[u8],
    length: usize,
    output: &mut [u8],
) -> Result<(), HandshakeError> {
    if length == 0
        || length > output.len()
        || length > 255 * TLS_SHA256_HASH_LENGTH
        || label.len() > 249
        || context.len() > 255
    {
        return Err(HandshakeError::InvalidLength);
    }
    let mut hkdf_label = [0u8; 514];
    let mut offset = 0;
    hkdf_label[offset..offset + 2].copy_from_slice(&(length as u16).to_be_bytes());
    offset += 2;
    hkdf_label[offset] = label.len() as u8 + 6;
    offset += 1;
    hkdf_label[offset..offset + 6].copy_from_slice(b"tls13 ");
    offset += 6;
    hkdf_label[offset..offset + label.len()].copy_from_slice(label);
    offset += label.len();
    hkdf_label[offset] = context.len() as u8;
    offset += 1;
    hkdf_label[offset..offset + context.len()].copy_from_slice(context);
    offset += context.len();

    let mut previous = [0u8; TLS_SHA256_HASH_LENGTH];
    let mut generated = 0;
    let mut counter = 1u8;
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    while generated < length {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret)
            .map_err(|_| HandshakeError::InvalidKey)?;
        if generated != 0 {
            mac.update(&previous);
        }
        mac.update(&hkdf_label[..offset]);
        mac.update(&[counter]);
        let block = mac.finalize().into_bytes();
        let count = (length - generated).min(TLS_SHA256_HASH_LENGTH);
        output[generated..generated + count].copy_from_slice(&block[..count]);
        previous.copy_from_slice(&block);
        generated += count;
        if generated < length {
            counter = counter
                .checked_add(1)
                .ok_or(HandshakeError::InvalidLength)?;
        }
    }
    Ok(())
}

pub struct X25519Ephemeral {
    secret: x25519_dalek::StaticSecret,
}

impl X25519Ephemeral {
    pub fn generate(seed: [u8; 32]) -> Result<Self, HandshakeError> {
        if seed.iter().all(|byte| *byte == 0) {
            return Err(HandshakeError::InvalidKey);
        }
        Ok(Self {
            secret: x25519_dalek::StaticSecret::from(seed),
        })
    }

    pub fn public_key(&self) -> [u8; 32] {
        x25519_dalek::PublicKey::from(&self.secret).to_bytes()
    }

    pub fn shared_secret(&self, peer_public: &[u8; 32]) -> [u8; 32] {
        let shared = self
            .secret
            .diffie_hellman(&x25519_dalek::PublicKey::from(*peer_public));
        *shared.as_bytes()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HandshakeState {
    Idle,
    WaitServerHello,
    WaitEncryptedExtensions,
    WaitCertificate,
    WaitCertificateVerify,
    WaitFinished,
    Established,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServerHello {
    pub cipher_suite: u16,
    pub public_key: [u8; 32],
}

pub fn build_client_hello(
    random: &[u8; 32],
    key_share: &[u8; 32],
    output: &mut [u8],
) -> Result<usize, Error> {
    let mut body = [0u8; 128];
    if output.len() < 4 + 64 {
        return Err(Error::InvalidLength);
    }
    let mut length = 0;
    body[length..length + 2].copy_from_slice(&TLS_VERSION_1_2.to_be_bytes());
    length += 2;
    body[length..length + 32].copy_from_slice(random);
    length += 32;
    body[length] = 0;
    length += 1;
    body[length..length + 2].copy_from_slice(&[0x13, 0x01]);
    length += 2;
    body[length] = 1;
    length += 1;
    body[length] = 0;
    length += 1;

    let extensions_start = length;
    body[extensions_start..extensions_start + 2].copy_from_slice(&[0, 45]);
    length += 2;
    body[length..length + 2].copy_from_slice(&[0, 43]);
    length += 2;
    body[length..length + 2].copy_from_slice(&[0, 5]);
    length += 2;
    body[length] = 3;
    length += 1;
    body[length..length + 2].copy_from_slice(&TLS_VERSION_1_3.to_be_bytes());
    length += 2;

    body[length..length + 2].copy_from_slice(&[0, 13]);
    length += 2;
    body[length..length + 2].copy_from_slice(&[0, 4]);
    length += 2;
    body[length..length + 2].copy_from_slice(&[0, 2]);
    length += 2;
    body[length..length + 2].copy_from_slice(&[4, 3]);
    length += 2;

    body[length..length + 2].copy_from_slice(&[0, 51]);
    length += 2;
    body[length..length + 2].copy_from_slice(&[0, 36]);
    length += 2;
    body[length..length + 2].copy_from_slice(&[0, 32]);
    length += 2;
    body[length..length + 2].copy_from_slice(&[0, 29]);
    length += 2;
    body[length..length + 2].copy_from_slice(&[0, 32]);
    length += 2;
    body[length..length + 32].copy_from_slice(key_share);
    length += 32;

    let extensions_length = length - extensions_start - 2;
    body[extensions_start..extensions_start + 2]
        .copy_from_slice(&(extensions_length as u16).to_be_bytes());
    build_handshake(TLS_HANDSHAKE_CLIENT_HELLO, &body[..length], output)
}

pub fn parse_server_hello(input: &[u8]) -> Result<(ServerHello, &[u8]), Error> {
    let (message, rest) = parse_handshake(input)?;
    if message.kind != TLS_HANDSHAKE_SERVER_HELLO || message.body.len() < 40 {
        return Err(Error::UnsupportedContentType);
    }
    let legacy_version = u16::from_be_bytes([message.body[0], message.body[1]]);
    if legacy_version != TLS_VERSION_1_2 {
        return Err(Error::InvalidLegacyVersion);
    }
    const HELLO_RETRY_REQUEST_RANDOM: [u8; 32] = [
        0xcf, 0x21, 0xad, 0x74, 0xe5, 0x9a, 0x61, 0x11, 0xbe, 0x1d, 0x8c, 0x02, 0x1e, 0x65, 0xb8,
        0x91, 0xc2, 0xa2, 0x11, 0x16, 0x7a, 0xbb, 0x8c, 0x5e, 0x07, 0x9e, 0x09, 0xe2, 0xc8, 0xa8,
        0x33, 0x9c,
    ];
    if message.body[2..34] == HELLO_RETRY_REQUEST_RANDOM {
        return Err(Error::UnsupportedContentType);
    }
    let mut offset = 34;
    let session_length = usize::from(message.body[offset]);
    if session_length != 0 {
        return Err(Error::InvalidLength);
    }
    offset += 1;
    if offset + session_length + 5 > message.body.len() {
        return Err(Error::Truncated);
    }
    offset += session_length;
    let cipher_suite = u16::from_be_bytes([message.body[offset], message.body[offset + 1]]);
    offset += 2;
    if message.body[offset] != 0 {
        return Err(Error::UnsupportedContentType);
    }
    offset += 1;
    if cipher_suite != 0x1301 {
        return Err(Error::InvalidLength);
    }
    let mut key_share = None;
    let mut supported_version = false;
    let mut seen_extensions = 0u8;
    if offset + 2 > message.body.len() {
        return Err(Error::Truncated);
    }
    let extension_length = usize::from(u16::from_be_bytes([
        message.body[offset],
        message.body[offset + 1],
    ]));
    offset += 2;
    let extensions_end = offset
        .checked_add(extension_length)
        .ok_or(Error::InvalidLength)?;
    if extensions_end > message.body.len() {
        return Err(Error::Truncated);
    }
    if extensions_end != message.body.len() {
        return Err(Error::InvalidLength);
    }
    while offset < extensions_end {
        if offset + 4 > extensions_end {
            return Err(Error::Truncated);
        }
        let extension_type = u16::from_be_bytes([message.body[offset], message.body[offset + 1]]);
        let length = usize::from(u16::from_be_bytes([
            message.body[offset + 2],
            message.body[offset + 3],
        ]));
        offset += 4;
        if offset + length > extensions_end {
            return Err(Error::Truncated);
        }
        match extension_type {
            43 => {
                if seen_extensions & 1 != 0 || length != 2 {
                    return Err(Error::InvalidLength);
                }
                let version = u16::from_be_bytes([message.body[offset], message.body[offset + 1]]);
                if version != TLS_VERSION_1_3 {
                    return Err(Error::InvalidLegacyVersion);
                }
                seen_extensions |= 1;
                supported_version = true;
            }
            51 => {
                if seen_extensions & 2 != 0 || length != 36 {
                    return Err(Error::InvalidLength);
                }
                let group = u16::from_be_bytes([message.body[offset], message.body[offset + 1]]);
                if group != 29 {
                    return Err(Error::UnsupportedContentType);
                }
                let mut public_key = [0u8; 32];
                public_key.copy_from_slice(&message.body[offset + 4..offset + 36]);
                key_share = Some(public_key);
                seen_extensions |= 2;
            }
            _ => return Err(Error::UnsupportedContentType),
        }
        offset += length;
    }
    if !supported_version || key_share.is_none() {
        return Err(Error::InvalidLength);
    }
    Ok((
        ServerHello {
            cipher_suite,
            public_key: key_share.ok_or(Error::InvalidLength)?,
        },
        rest,
    ))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CertificateVerify<'a> {
    pub signature_scheme: u16,
    pub signature: &'a [u8],
}

pub fn parse_certificate_verify(input: &[u8]) -> Result<(CertificateVerify<'_>, &[u8]), Error> {
    let (message, rest) = parse_handshake(input)?;
    if message.kind != TLS_HANDSHAKE_CERTIFICATE_VERIFY || message.body.len() < 4 {
        return Err(Error::UnsupportedContentType);
    }
    let signature_scheme = u16::from_be_bytes([message.body[0], message.body[1]]);
    let signature_length = usize::from(u16::from_be_bytes([message.body[2], message.body[3]]));
    if signature_length > TLS_MAX_PLAINTEXT_LENGTH || message.body.len() != 4 + signature_length {
        return Err(Error::InvalidLength);
    }
    Ok((
        CertificateVerify {
            signature_scheme,
            signature: &message.body[4..],
        },
        rest,
    ))
}

pub(super) fn validate_server_certificate(message: &HandshakeMessage<'_>) -> Result<(), Error> {
    let body = message.body;
    if message.kind != TLS_HANDSHAKE_CERTIFICATE || body.len() < 7 || body[0] != 0 {
        return Err(Error::InvalidLength);
    }
    let list_length =
        (usize::from(body[1]) << 16) | (usize::from(body[2]) << 8) | usize::from(body[3]);
    let list_end = 4usize
        .checked_add(list_length)
        .ok_or(Error::InvalidLength)?;
    if list_length == 0 || list_end != body.len() {
        return Err(Error::InvalidLength);
    }
    let mut offset = 4;
    while offset < list_end {
        if offset + 3 > list_end {
            return Err(Error::Truncated);
        }
        let certificate_length = (usize::from(body[offset]) << 16)
            | (usize::from(body[offset + 1]) << 8)
            | usize::from(body[offset + 2]);
        offset += 3;
        if certificate_length == 0 || offset + certificate_length + 2 > list_end {
            return Err(Error::InvalidLength);
        }
        offset += certificate_length;
        let extension_length = usize::from(u16::from_be_bytes([body[offset], body[offset + 1]]));
        offset += 2;
        if offset + extension_length > list_end {
            return Err(Error::Truncated);
        }
        offset += extension_length;
    }
    Ok(())
}

pub fn parse_finished(input: &[u8], expected_length: usize) -> Result<(&[u8], &[u8]), Error> {
    let (message, rest) = parse_handshake(input)?;
    if message.kind != TLS_HANDSHAKE_FINISHED {
        return Err(Error::UnsupportedContentType);
    }
    if message.body.len() != expected_length {
        return Err(Error::InvalidLength);
    }
    Ok((message.body, rest))
}

pub fn derive_handshake_traffic_secret(
    shared_secret: &[u8],
    transcript_hash: &[u8],
    server: bool,
) -> Result<[u8; TLS_SHA256_HASH_LENGTH], HandshakeError> {
    let (_, client_traffic_secret, server_traffic_secret) =
        derive_handshake_secrets(shared_secret, transcript_hash)?;
    Ok(if server {
        server_traffic_secret
    } else {
        client_traffic_secret
    })
}

fn empty_transcript_hash() -> [u8; TLS_SHA256_HASH_LENGTH] {
    use sha2::Digest;
    let digest = sha2::Sha256::digest([]);
    let mut output = [0; TLS_SHA256_HASH_LENGTH];
    output.copy_from_slice(&digest);
    output
}

fn derive_secret_sha256(
    secret: &[u8],
    label: &[u8],
    transcript_hash: &[u8],
) -> Result<[u8; TLS_SHA256_HASH_LENGTH], HandshakeError> {
    if secret.len() != TLS_SHA256_HASH_LENGTH || transcript_hash.len() != TLS_SHA256_HASH_LENGTH {
        return Err(HandshakeError::InvalidLength);
    }
    let mut output = [0; TLS_SHA256_HASH_LENGTH];
    hkdf_expand_label_sha256(
        secret,
        label,
        transcript_hash,
        TLS_SHA256_HASH_LENGTH,
        &mut output,
    )?;
    Ok(output)
}

pub(super) fn derive_handshake_secrets(
    shared_secret: &[u8],
    transcript_hash: &[u8],
) -> Result<
    (
        [u8; TLS_SHA256_HASH_LENGTH],
        [u8; TLS_SHA256_HASH_LENGTH],
        [u8; TLS_SHA256_HASH_LENGTH],
    ),
    HandshakeError,
> {
    if shared_secret.len() != TLS_SHA256_HASH_LENGTH
        || transcript_hash.len() != TLS_SHA256_HASH_LENGTH
    {
        return Err(HandshakeError::InvalidLength);
    }
    if shared_secret.iter().all(|byte| *byte == 0) {
        return Err(HandshakeError::InvalidKey);
    }

    let mut early = [0u8; TLS_SHA256_HASH_LENGTH];
    let zeroes = [0u8; TLS_SHA256_HASH_LENGTH];
    hkdf_extract_sha256(&[0u8; TLS_SHA256_HASH_LENGTH], &zeroes, &mut early)?;
    let derived = derive_secret_sha256(&early, b"derived", &empty_transcript_hash())?;
    let mut handshake_secret = [0u8; TLS_SHA256_HASH_LENGTH];
    hkdf_extract_sha256(&derived, shared_secret, &mut handshake_secret)?;
    let client_traffic_secret =
        derive_secret_sha256(&handshake_secret, b"c hs traffic", transcript_hash)?;
    let server_traffic_secret =
        derive_secret_sha256(&handshake_secret, b"s hs traffic", transcript_hash)?;
    Ok((
        handshake_secret,
        client_traffic_secret,
        server_traffic_secret,
    ))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FinishedKeys {
    pub server_verify_data: [u8; TLS_SHA256_HASH_LENGTH],
    pub client_verify_data: [u8; TLS_SHA256_HASH_LENGTH],
}

pub fn derive_finished_verify_data(
    base_key: &[u8],
    transcript_hash: &[u8],
) -> Result<[u8; TLS_SHA256_HASH_LENGTH], HandshakeError> {
    use hmac::Mac;
    let mac = finished_mac(base_key, transcript_hash)?;
    let bytes = mac.finalize().into_bytes();
    let mut output = [0u8; TLS_SHA256_HASH_LENGTH];
    output.copy_from_slice(&bytes);
    Ok(output)
}

fn finished_mac(
    base_key: &[u8],
    transcript_hash: &[u8],
) -> Result<hmac::Hmac<sha2::Sha256>, HandshakeError> {
    if base_key.len() != TLS_SHA256_HASH_LENGTH || transcript_hash.len() != TLS_SHA256_HASH_LENGTH {
        return Err(HandshakeError::InvalidLength);
    }
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    let mut finished_key = [0u8; TLS_SHA256_HASH_LENGTH];
    hkdf_expand_label_sha256(
        base_key,
        b"finished",
        &[],
        TLS_SHA256_HASH_LENGTH,
        &mut finished_key,
    )?;
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&finished_key)
        .map_err(|_| HandshakeError::InvalidKey)?;
    mac.update(transcript_hash);
    Ok(mac)
}

pub fn verify_finished_verify_data(
    base_key: &[u8],
    transcript_hash: &[u8],
    verify_data: &[u8],
) -> Result<(), HandshakeError> {
    if verify_data.len() != TLS_SHA256_HASH_LENGTH {
        return Err(HandshakeError::InvalidLength);
    }
    use hmac::Mac;
    finished_mac(base_key, transcript_hash)?
        .verify_slice(verify_data)
        .map_err(|_| HandshakeError::AuthenticationFailed)
}

pub fn derive_finished_keys(
    client_traffic_secret: &[u8],
    server_traffic_secret: &[u8],
    transcript_hash: &[u8],
) -> Result<FinishedKeys, HandshakeError> {
    Ok(FinishedKeys {
        client_verify_data: derive_finished_verify_data(client_traffic_secret, transcript_hash)?,
        server_verify_data: derive_finished_verify_data(server_traffic_secret, transcript_hash)?,
    })
}

pub fn derive_application_secrets(
    handshake_secret: &[u8],
    transcript_hash: &[u8],
) -> Result<([u8; TLS_SHA256_HASH_LENGTH], [u8; TLS_SHA256_HASH_LENGTH]), HandshakeError> {
    if handshake_secret.len() != TLS_SHA256_HASH_LENGTH
        || transcript_hash.len() != TLS_SHA256_HASH_LENGTH
    {
        return Err(HandshakeError::InvalidLength);
    }
    let derived = derive_secret_sha256(handshake_secret, b"derived", &empty_transcript_hash())?;
    let mut master = [0u8; TLS_SHA256_HASH_LENGTH];
    hkdf_extract_sha256(&derived, &[0u8; TLS_SHA256_HASH_LENGTH], &mut master)?;
    let client = derive_secret_sha256(&master, b"c ap traffic", transcript_hash)?;
    let server = derive_secret_sha256(&master, b"s ap traffic", transcript_hash)?;
    Ok((client, server))
}

pub fn verify_certificate_verify_p256(
    sec1_public_key: &[u8],
    transcript_hash: &[u8; TLS_SHA256_HASH_LENGTH],
    signature: &CertificateVerify<'_>,
) -> Result<(), Error> {
    if signature.signature_scheme != 0x0403 {
        return Err(Error::UnsupportedContentType);
    }
    use p256::ecdsa::{DerSignature, VerifyingKey, signature::Verifier};
    let key = sec1_public_key
        .strip_prefix(&[0])
        .unwrap_or(sec1_public_key);
    let verifying_key = VerifyingKey::from_sec1_bytes(key).map_err(|_| Error::InvalidLength)?;
    let context = b"TLS 1.3, server CertificateVerify";
    let offset = 64;
    if offset + context.len() + 1 + transcript_hash.len() > 256 {
        return Err(Error::InvalidLength);
    }
    let mut message = [0u8; 256];
    message[..64].fill(0x20);
    let mut offset = 64;
    message[offset..offset + context.len()].copy_from_slice(context);
    offset += context.len();
    message[offset] = 0;
    offset += 1;
    message[offset..offset + transcript_hash.len()].copy_from_slice(transcript_hash);
    offset += transcript_hash.len();
    let signature =
        DerSignature::try_from(signature.signature).map_err(|_| Error::InvalidLength)?;
    verifying_key
        .verify(&message[..offset], &signature)
        .map_err(|_| Error::AuthenticationFailed)
}
