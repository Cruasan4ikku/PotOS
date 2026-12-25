use super::*;

fn test_server_hello(key_share: &[u8; 32]) -> ([u8; 90], usize) {
    let mut body = [0u8; 86];
    body[0..2].copy_from_slice(&TLS_VERSION_1_2.to_be_bytes());
    body[2..34].copy_from_slice(&[4u8; 32]);
    body[34] = 0;
    body[35..37].copy_from_slice(&0x1301u16.to_be_bytes());
    body[37] = 0;
    body[38..40].copy_from_slice(&46u16.to_be_bytes());
    body[40..42].copy_from_slice(&43u16.to_be_bytes());
    body[42..44].copy_from_slice(&2u16.to_be_bytes());
    body[44..46].copy_from_slice(&TLS_VERSION_1_3.to_be_bytes());
    body[46..48].copy_from_slice(&51u16.to_be_bytes());
    body[48..50].copy_from_slice(&36u16.to_be_bytes());
    body[50..52].copy_from_slice(&29u16.to_be_bytes());
    body[52..54].copy_from_slice(&32u16.to_be_bytes());
    body[54..86].copy_from_slice(key_share);
    let mut server = [0u8; 90];
    let length = build_handshake(TLS_HANDSHAKE_SERVER_HELLO, &body, &mut server).unwrap();
    (server, length)
}

#[test]
fn parses_fragmented_records_and_rejects_bad_versions() {
    let mut record = [0; 23];
    let length = build_record(TLS_CONTENT_HANDSHAKE, b"hello", &mut record).unwrap();
    let (parsed, rest) = parse_record(&record[..length]).unwrap();
    assert_eq!(parsed.fragment, b"hello");
    assert!(rest.is_empty());

    record[1..3].copy_from_slice(&0x0301u16.to_be_bytes());
    assert_eq!(
        parse_record(&record[..length]),
        Err(Error::InvalidLegacyVersion)
    );
}

#[test]
fn parses_alert_and_rejects_invalid_alert_length() {
    assert_eq!(parse_alert(&[2, 40]), Ok((2, 40)));
    assert_eq!(parse_alert(&[2]), Err(Error::InvalidAlert));
}

#[test]
fn parses_bounded_tls13_handshake_messages() {
    let mut output = [0; 32];
    let length = build_handshake(TLS_HANDSHAKE_FINISHED, b"verify", &mut output).unwrap();
    let (message, rest) = parse_handshake(&output[..length]).unwrap();
    assert_eq!(message.kind, TLS_HANDSHAKE_FINISHED);
    assert_eq!(message.body, b"verify");
    assert!(rest.is_empty());
}

#[test]
fn aes128_gcm_seals_and_opens_bounded_record() {
    let key = [7u8; 16];
    let mut sender = Aead128Gcm::new(&key).unwrap();
    let mut receiver = Aead128Gcm::new(&key).unwrap();
    let aad = [23u8, 3, 3, 0, 16];
    let mut ciphertext = [0; 32];
    let ciphertext_length = sender.seal(&aad, b"TLS payload", &mut ciphertext).unwrap();
    let mut plaintext = [0; 32];
    let plaintext_length = receiver
        .open(&aad, &ciphertext[..ciphertext_length], &mut plaintext)
        .unwrap();
    assert_eq!(&plaintext[..plaintext_length], b"TLS payload");

    ciphertext[ciphertext_length - 1] ^= 1;
    assert_eq!(
        receiver.open(&aad, &ciphertext[..ciphertext_length], &mut plaintext),
        Err(Error::AuthenticationFailed)
    );
}

#[test]
fn hkdf_and_x25519_primitives_produce_symmetric_secrets() {
    let mut extracted = [0; TLS_SHA256_HASH_LENGTH];
    hkdf_extract_sha256(&[0; 32], b"x25519-shared-secret", &mut extracted).unwrap();
    let mut expanded = [0; 32];
    hkdf_expand_label_sha256(&extracted, b"handshake traffic", b"", 32, &mut expanded).unwrap();
    assert_ne!(expanded, [0; 32]);
    let mut maximum_output = [0; 255 * TLS_SHA256_HASH_LENGTH];
    hkdf_expand_label_sha256(
        &extracted,
        b"maximum output",
        b"",
        maximum_output.len(),
        &mut maximum_output,
    )
    .unwrap();
    assert_ne!(maximum_output, [0; 255 * TLS_SHA256_HASH_LENGTH]);

    let client = X25519Ephemeral::generate([7u8; 32]).unwrap();
    let server = X25519Ephemeral::generate([11u8; 32]).unwrap();
    assert_eq!(
        client.shared_secret(&server.public_key()),
        server.shared_secret(&client.public_key())
    );
}

#[test]
fn hkdf_extract_matches_rfc5869_sha256_case_one() {
    let salt = [
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c,
    ];
    let ikm = [0x0b; 22];
    let expected = [
        0x07, 0x77, 0x09, 0x36, 0x2c, 0x2e, 0x32, 0xdf, 0x0d, 0xdc, 0x3f, 0x0d, 0xc4, 0x7b, 0xba,
        0x63, 0x90, 0xb6, 0xc7, 0x3b, 0xb5, 0x0f, 0x9c, 0x31, 0x22, 0xec, 0x84, 0x4a, 0xd7, 0xc2,
        0xb3, 0xe5,
    ];
    let mut output = [0; TLS_SHA256_HASH_LENGTH];
    hkdf_extract_sha256(&salt, &ikm, &mut output).unwrap();
    assert_eq!(output, expected);
}

#[test]
fn transcript_sha256_has_fixed_length() {
    let mut transcript = TranscriptSha256::new();
    transcript.update(b"ClientHello").unwrap();
    transcript.update(b"ServerHello").unwrap();
    let digest = transcript.finish();
    assert_eq!(digest.len(), 32);
    assert_ne!(digest, [0; 32]);
    assert_eq!(transcript.finish(), digest);
    assert_eq!(
        transcript.update(&[0; TLS_MAX_TRANSCRIPT_LENGTH]),
        Err(HandshakeError::InvalidLength)
    );
}

#[test]
fn builds_client_hello_and_parses_server_hello() {
    let mut client = [0u8; 160];
    let random = [3u8; 32];
    let key_share = [5u8; 32];
    let client_length = build_client_hello(&random, &key_share, &mut client).unwrap();
    let (message, rest) = parse_handshake(&client[..client_length]).unwrap();
    assert_eq!(message.kind, TLS_HANDSHAKE_CLIENT_HELLO);
    assert!(rest.is_empty());

    let (server, server_length) = test_server_hello(&[9u8; 32]);
    let (hello, rest) = parse_server_hello(&server[..server_length]).unwrap();
    assert_eq!(hello.cipher_suite, 0x1301);
    assert_eq!(hello.public_key, [9u8; 32]);
    assert!(rest.is_empty());
}

#[test]
fn server_hello_requires_tls13_version_and_exact_known_extensions() {
    let (mut server, length) = test_server_hello(&[9u8; 32]);
    server[4 + 44..4 + 46].copy_from_slice(&TLS_VERSION_1_2.to_be_bytes());
    assert_eq!(
        parse_server_hello(&server[..length]),
        Err(Error::InvalidLegacyVersion)
    );

    let (mut server, length) = test_server_hello(&[9u8; 32]);
    server[4 + 46..4 + 48].copy_from_slice(&43u16.to_be_bytes());
    assert_eq!(
        parse_server_hello(&server[..length]),
        Err(Error::InvalidLength)
    );

    let (mut server, length) = test_server_hello(&[9u8; 32]);
    server[4 + 37] = 1;
    assert_eq!(
        parse_server_hello(&server[..length]),
        Err(Error::UnsupportedContentType)
    );
}

#[test]
fn tls13_finished_and_application_key_schedule_are_distinct() {
    let handshake_secret = [3u8; TLS_SHA256_HASH_LENGTH];
    let transcript = [9u8; TLS_SHA256_HASH_LENGTH];
    let client_secret = [4u8; TLS_SHA256_HASH_LENGTH];
    let server_secret = [5u8; TLS_SHA256_HASH_LENGTH];
    let finished = derive_finished_keys(&client_secret, &server_secret, &transcript).unwrap();
    assert_ne!(finished.server_verify_data, finished.client_verify_data);
    assert_ne!(finished.server_verify_data, [0u8; TLS_SHA256_HASH_LENGTH]);
    assert_ne!(finished.client_verify_data, [0u8; TLS_SHA256_HASH_LENGTH]);

    let (client_app, server_app) =
        derive_application_secrets(&handshake_secret, &transcript).unwrap();
    assert_ne!(client_app, server_app);
    assert_ne!(client_app, [0u8; TLS_SHA256_HASH_LENGTH]);
    assert_ne!(server_app, [0u8; TLS_SHA256_HASH_LENGTH]);
}

#[test]
fn tls13_handshake_key_schedule_matches_rfc8448() {
    let shared_secret = [
        0x8b, 0xd4, 0x05, 0x4f, 0xb5, 0x5b, 0x9d, 0x63, 0xfd, 0xfb, 0xac, 0xf9, 0xf0, 0x4b, 0x9f,
        0x0d, 0x35, 0xe6, 0xd6, 0x3f, 0x53, 0x75, 0x63, 0xef, 0xd4, 0x62, 0x72, 0x90, 0x0f, 0x89,
        0x49, 0x2d,
    ];
    let transcript_hash = [
        0x86, 0x0c, 0x06, 0xed, 0xc0, 0x78, 0x58, 0xee, 0x8e, 0x78, 0xf0, 0xe7, 0x42, 0x8c, 0x58,
        0xed, 0xd6, 0xb4, 0x3f, 0x2c, 0xa3, 0xe6, 0xe9, 0x5f, 0x02, 0xed, 0x06, 0x3c, 0xf0, 0xe1,
        0xca, 0xd8,
    ];
    let expected_handshake_secret = [
        0x1d, 0xc8, 0x26, 0xe9, 0x36, 0x06, 0xaa, 0x6f, 0xdc, 0x0a, 0xad, 0xc1, 0x2f, 0x74, 0x1b,
        0x01, 0x04, 0x6a, 0xa6, 0xb9, 0x9f, 0x69, 0x1e, 0xd2, 0x21, 0xa9, 0xf0, 0xca, 0x04, 0x3f,
        0xbe, 0xac,
    ];
    let expected_client_traffic_secret = [
        0xb3, 0xed, 0xdb, 0x12, 0x6e, 0x06, 0x7f, 0x35, 0xa7, 0x80, 0xb3, 0xab, 0xf4, 0x5e, 0x2d,
        0x8f, 0x3b, 0x1a, 0x95, 0x07, 0x38, 0xf5, 0x2e, 0x96, 0x00, 0x74, 0x6a, 0x0e, 0x27, 0xa5,
        0x5a, 0x21,
    ];
    let expected_server_traffic_secret = [
        0xb6, 0x7b, 0x7d, 0x69, 0x0c, 0xc1, 0x6c, 0x4e, 0x75, 0xe5, 0x42, 0x13, 0xcb, 0x2d, 0x37,
        0xb4, 0xe9, 0xc9, 0x12, 0xbc, 0xde, 0xd9, 0x10, 0x5d, 0x42, 0xbe, 0xfd, 0x59, 0xd3, 0x91,
        0xad, 0x38,
    ];

    assert_eq!(
        derive_handshake_secrets(&shared_secret, &transcript_hash).unwrap(),
        (
            expected_handshake_secret,
            expected_client_traffic_secret,
            expected_server_traffic_secret
        )
    );
}

#[test]
fn tls13_key_schedule_rejects_bad_hash_lengths_and_zero_dh_secret() {
    assert_eq!(
        derive_handshake_traffic_secret(&[1; 32], &[2; 31], false),
        Err(HandshakeError::InvalidLength)
    );
    assert_eq!(
        derive_handshake_traffic_secret(&[0; 32], &[2; 32], false),
        Err(HandshakeError::InvalidKey)
    );
    assert_eq!(
        derive_finished_verify_data(&[3; 32], &[4; 31]),
        Err(HandshakeError::InvalidLength)
    );
    assert_eq!(
        verify_finished_verify_data(&[3; 32], &[4; 32], &[0; 32]),
        Err(HandshakeError::AuthenticationFailed)
    );
    assert_eq!(
        derive_application_secrets(&[3; 31], &[4; 32]),
        Err(HandshakeError::InvalidLength)
    );

    let mut handshake = Tls13Handshake::start([7u8; 32]).unwrap();
    let server_hello = ServerHello {
        cipher_suite: 0x1301,
        public_key: [0; 32],
    };
    let mut client_hello = [0u8; 160];
    let client_length =
        build_client_hello(&[1; 32], &handshake.public_key(), &mut client_hello).unwrap();
    handshake
        .on_client_hello_sent(&client_hello[..client_length])
        .unwrap();
    let (server_message, server_length) = test_server_hello(&server_hello.public_key);
    assert_eq!(
        handshake.on_server_hello(&server_message[..server_length]),
        Err(HandshakeError::InvalidKey)
    );
    assert_eq!(handshake.state(), HandshakeState::WaitServerHello);
}

#[test]
fn handshake_state_derives_traffic_secrets_and_establishes() {
    let mut handshake = Tls13Handshake::start([7u8; 32]).unwrap();
    let server = X25519Ephemeral::generate([11u8; 32]).unwrap();
    let mut client_hello = [0u8; 160];
    let client_length =
        build_client_hello(&[21u8; 32], &handshake.public_key(), &mut client_hello).unwrap();
    handshake
        .on_client_hello_sent(&client_hello[..client_length])
        .unwrap();
    assert_eq!(
        handshake.on_client_hello_sent(&client_hello[..client_length]),
        Err(HandshakeError::InvalidLength)
    );
    let (server_message, server_length) = test_server_hello(&server.public_key());
    handshake
        .on_server_hello(&server_message[..server_length])
        .unwrap();
    assert_eq!(handshake.state(), HandshakeState::WaitEncryptedExtensions);
    assert_ne!(*handshake.client_traffic_secret(), [0u8; 32]);
    assert_ne!(*handshake.server_traffic_secret(), [0u8; 32]);
    let mut encrypted_extensions = [0u8; 6];
    let ee_length = build_handshake(
        TLS_HANDSHAKE_ENCRYPTED_EXTENSIONS,
        &[0, 0],
        &mut encrypted_extensions,
    )
    .unwrap();
    handshake
        .record_peer_handshake_message(&encrypted_extensions[..ee_length])
        .unwrap();

    let certificate_body = [0, 0, 0, 6, 0, 0, 1, 0x30, 0, 0];
    let mut certificate = [0u8; 14];
    let certificate_length = build_handshake(
        TLS_HANDSHAKE_CERTIFICATE,
        &certificate_body,
        &mut certificate,
    )
    .unwrap();
    handshake
        .record_peer_handshake_message(&certificate[..certificate_length])
        .unwrap();

    use p256::ecdsa::{Signature, SigningKey, signature::Signer};
    let signing_key = SigningKey::from_slice(&[13u8; 32]).unwrap();
    let public_key = signing_key.verifying_key().to_encoded_point(false);
    let transcript_before_verify = handshake.transcript_hash();
    let mut signed = [0u8; 256];
    signed[..64].fill(0x20);
    let context = b"TLS 1.3, server CertificateVerify";
    signed[64..64 + context.len()].copy_from_slice(context);
    signed[64 + context.len()] = 0;
    let signed_length = 64 + context.len() + 1 + transcript_before_verify.len();
    signed[64 + context.len() + 1..signed_length].copy_from_slice(&transcript_before_verify);
    let signature: Signature = signing_key.sign(&signed[..signed_length]);
    let der = signature.to_der();
    let mut certificate_verify_body = [0u8; 4 + 72];
    certificate_verify_body[..2].copy_from_slice(&0x0403u16.to_be_bytes());
    certificate_verify_body[2..4].copy_from_slice(&(der.as_bytes().len() as u16).to_be_bytes());
    certificate_verify_body[4..4 + der.as_bytes().len()].copy_from_slice(der.as_bytes());
    let mut certificate_verify = [0u8; 4 + 4 + 72];
    let certificate_verify_length = build_handshake(
        TLS_HANDSHAKE_CERTIFICATE_VERIFY,
        &certificate_verify_body[..4 + der.as_bytes().len()],
        &mut certificate_verify,
    )
    .unwrap();
    let mut invalid_certificate_verify = certificate_verify;
    invalid_certificate_verify[certificate_verify_length - 1] ^= 1;
    assert_eq!(
        handshake.on_server_certificate_verify(
            public_key.as_bytes(),
            &invalid_certificate_verify[..certificate_verify_length],
        ),
        Err(HandshakeError::AuthenticationFailed)
    );
    handshake
        .on_server_certificate_verify(
            public_key.as_bytes(),
            &certificate_verify[..certificate_verify_length],
        )
        .unwrap();
    assert_eq!(handshake.state(), HandshakeState::WaitFinished);
    let transcript = handshake.transcript_hash();
    let invalid_finished = {
        let mut message = [0u8; 4 + TLS_SHA256_HASH_LENGTH];
        let length = build_handshake(
            TLS_HANDSHAKE_FINISHED,
            &[0; TLS_SHA256_HASH_LENGTH],
            &mut message,
        )
        .unwrap();
        (message, length)
    };
    assert_eq!(
        handshake.on_server_finished(&invalid_finished.0[..invalid_finished.1]),
        Err(HandshakeError::AuthenticationFailed)
    );
    assert_eq!(handshake.state(), HandshakeState::WaitFinished);
    assert_eq!(handshake.transcript_hash(), transcript);
    let verify_data =
        derive_finished_verify_data(handshake.server_traffic_secret(), &transcript).unwrap();
    let mut finished_message = [0u8; 4 + TLS_SHA256_HASH_LENGTH];
    let finished_length =
        build_handshake(TLS_HANDSHAKE_FINISHED, &verify_data, &mut finished_message).unwrap();
    handshake
        .on_server_finished(&finished_message[..finished_length])
        .unwrap();
    assert!(handshake.established());
    assert_ne!(handshake.transcript_hash(), transcript);
}

#[test]
fn verifies_p256_certificate_verify_signature() {
    use p256::ecdsa::{Signature, SigningKey, signature::Signer};
    let signing_key = SigningKey::from_slice(&[13u8; 32]).unwrap();
    let public_key = signing_key.verifying_key().to_encoded_point(false);
    let transcript = [21u8; TLS_SHA256_HASH_LENGTH];
    let mut signed = [0u8; 256];
    signed[..64].fill(0x20);
    let context = b"TLS 1.3, server CertificateVerify";
    signed[64..64 + context.len()].copy_from_slice(context);
    signed[64 + context.len()] = 0;
    let signed_length = 64 + context.len() + 1 + transcript.len();
    signed[64 + context.len() + 1..signed_length].copy_from_slice(&transcript);
    let signature: Signature = signing_key.sign(&signed[..signed_length]);
    let der = signature.to_der();
    let verify = CertificateVerify {
        signature_scheme: 0x0403,
        signature: der.as_bytes(),
    };
    assert_eq!(
        verify_certificate_verify_p256(public_key.as_bytes(), &transcript, &verify),
        Ok(())
    );

    let mut bad = der.as_bytes().to_vec();
    *bad.last_mut().unwrap() ^= 1;
    let bad_verify = CertificateVerify {
        signature_scheme: 0x0403,
        signature: &bad,
    };
    assert_eq!(
        verify_certificate_verify_p256(public_key.as_bytes(), &transcript, &bad_verify),
        Err(Error::AuthenticationFailed)
    );
}
