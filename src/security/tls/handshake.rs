use super::*;

use super::crypto::{derive_handshake_secrets, validate_server_certificate};

pub struct Tls13Handshake {
    state: HandshakeState,
    client_ephemeral: X25519Ephemeral,
    transcript: TranscriptSha256,
    cipher_suite: u16,
    handshake_secret: [u8; TLS_SHA256_HASH_LENGTH],
    client_traffic_secret: [u8; TLS_SHA256_HASH_LENGTH],
    server_traffic_secret: [u8; TLS_SHA256_HASH_LENGTH],
}

impl Tls13Handshake {
    pub fn start(client_seed: [u8; 32]) -> Result<Self, HandshakeError> {
        let client_ephemeral = X25519Ephemeral::generate(client_seed)?;
        Ok(Self {
            state: HandshakeState::Idle,
            client_ephemeral,
            transcript: TranscriptSha256::new(),
            cipher_suite: 0,
            handshake_secret: [0; TLS_SHA256_HASH_LENGTH],
            client_traffic_secret: [0; TLS_SHA256_HASH_LENGTH],
            server_traffic_secret: [0; TLS_SHA256_HASH_LENGTH],
        })
    }

    pub fn state(&self) -> HandshakeState {
        self.state
    }

    pub fn public_key(&self) -> [u8; 32] {
        self.client_ephemeral.public_key()
    }

    pub fn on_client_hello_sent(&mut self, client_hello: &[u8]) -> Result<(), HandshakeError> {
        if self.state != HandshakeState::Idle {
            return Err(HandshakeError::InvalidLength);
        }
        let (message, rest) =
            parse_handshake(client_hello).map_err(|_| HandshakeError::InvalidLength)?;
        if message.kind != TLS_HANDSHAKE_CLIENT_HELLO || !rest.is_empty() {
            return Err(HandshakeError::InvalidLength);
        }
        let mut transcript = self.transcript.clone();
        transcript.update(client_hello)?;
        self.transcript = transcript;
        self.state = HandshakeState::WaitServerHello;
        Ok(())
    }

    pub fn on_server_hello(&mut self, server_hello: &[u8]) -> Result<(), HandshakeError> {
        if self.state != HandshakeState::WaitServerHello {
            return Err(HandshakeError::InvalidLength);
        }
        let (server, rest) =
            parse_server_hello(server_hello).map_err(|_| HandshakeError::Unsupported)?;
        if !rest.is_empty() {
            return Err(HandshakeError::InvalidLength);
        }
        if server.cipher_suite != 0x1301 {
            return Err(HandshakeError::Unsupported);
        }
        let mut transcript = self.transcript.clone();
        transcript.update(server_hello)?;
        let transcript_hash = transcript.finish();
        let shared = self.client_ephemeral.shared_secret(&server.public_key);
        let (handshake_secret, client_traffic_secret, server_traffic_secret) =
            derive_handshake_secrets(&shared, &transcript_hash)?;
        self.transcript = transcript;
        self.handshake_secret = handshake_secret;
        self.client_traffic_secret = client_traffic_secret;
        self.server_traffic_secret = server_traffic_secret;
        self.cipher_suite = server.cipher_suite;
        self.state = HandshakeState::WaitEncryptedExtensions;
        Ok(())
    }

    pub fn record_peer_handshake_message(
        &mut self,
        message_bytes: &[u8],
    ) -> Result<(), HandshakeError> {
        let (message, rest) =
            parse_handshake(message_bytes).map_err(|_| HandshakeError::InvalidLength)?;
        if !rest.is_empty() {
            return Err(HandshakeError::InvalidLength);
        }
        let next_state = match (self.state, message.kind) {
            (HandshakeState::WaitEncryptedExtensions, TLS_HANDSHAKE_ENCRYPTED_EXTENSIONS) => {
                if message.body != [0, 0] {
                    return Err(HandshakeError::Unsupported);
                }
                HandshakeState::WaitCertificate
            }
            (HandshakeState::WaitCertificate, TLS_HANDSHAKE_CERTIFICATE) => {
                validate_server_certificate(&message).map_err(|_| HandshakeError::InvalidLength)?;
                HandshakeState::WaitCertificateVerify
            }
            _ => return Err(HandshakeError::Unsupported),
        };
        let mut transcript = self.transcript.clone();
        transcript.update(message_bytes)?;
        self.transcript = transcript;
        self.state = next_state;
        Ok(())
    }

    pub fn on_server_certificate_verify(
        &mut self,
        sec1_public_key: &[u8],
        message_bytes: &[u8],
    ) -> Result<(), HandshakeError> {
        if self.state != HandshakeState::WaitCertificateVerify {
            return Err(HandshakeError::Unsupported);
        }
        let (signature, rest) =
            parse_certificate_verify(message_bytes).map_err(|_| HandshakeError::InvalidLength)?;
        if !rest.is_empty() || signature.signature_scheme != 0x0403 {
            return Err(HandshakeError::Unsupported);
        }
        let transcript_hash = self.transcript.finish();
        verify_certificate_verify_p256(sec1_public_key, &transcript_hash, &signature)
            .map_err(|_| HandshakeError::AuthenticationFailed)?;
        self.transcript.update(message_bytes)?;
        self.state = HandshakeState::WaitFinished;
        Ok(())
    }

    pub fn on_server_finished(&mut self, finished_message: &[u8]) -> Result<(), HandshakeError> {
        if self.state != HandshakeState::WaitFinished {
            return Err(HandshakeError::Unsupported);
        }
        let (verify_data, rest) = parse_finished(finished_message, TLS_SHA256_HASH_LENGTH)
            .map_err(|_| HandshakeError::InvalidLength)?;
        if !rest.is_empty() {
            return Err(HandshakeError::InvalidLength);
        }
        let transcript_hash = self.transcript.finish();
        verify_finished_verify_data(&self.server_traffic_secret, &transcript_hash, verify_data)?;
        self.transcript.update(finished_message)?;
        self.state = HandshakeState::Established;
        Ok(())
    }

    pub fn established(&self) -> bool {
        self.state == HandshakeState::Established
    }

    pub fn client_traffic_secret(&self) -> &[u8; TLS_SHA256_HASH_LENGTH] {
        &self.client_traffic_secret
    }

    pub fn server_traffic_secret(&self) -> &[u8; TLS_SHA256_HASH_LENGTH] {
        &self.server_traffic_secret
    }

    #[cfg(test)]
    pub(crate) fn transcript_hash(&self) -> [u8; TLS_SHA256_HASH_LENGTH] {
        self.transcript.finish()
    }
}
