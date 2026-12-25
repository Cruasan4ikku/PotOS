use super::parser::{parse_time, read_element};
use super::*;

fn element(tag: u8, value: &[u8]) -> alloc::vec::Vec<u8> {
    let mut der = alloc::vec![tag];
    if value.len() < 128 {
        der.push(value.len() as u8);
    } else {
        der.push(0x81);
        der.push(value.len() as u8);
    }
    der.extend_from_slice(value);
    der
}

#[test]
fn wildcard_dns_names_match_one_label_only() {
    assert!(dns_name_matches(b"*.example.test", b"www.example.test"));
    assert!(!dns_name_matches(b"*.example.test", b"a.b.example.test"));
    assert!(dns_name_matches(b"example.test", b"EXAMPLE.TEST"));
}

#[test]
fn rejects_invalid_dns_wildcard_and_expired_policy() {
    let mut cert = Certificate::empty(b"unused");
    cert.not_before = 100;
    cert.not_after = 200;
    cert.dns_names[0] = Some(DnsName {
        bytes: b"*.example.test",
    });
    assert_eq!(
        validate_chain(&[cert], &[&b"root"[..]], "a.example.test", 201),
        Err(Error::CertificateExpired)
    );
}

#[test]
fn der_time_parser_handles_utc_dates() {
    assert_eq!(parse_time(b"250101000000Z", 0x17).unwrap(), 1735689600);
    assert!(parse_time(b"250132000000Z", 0x17).is_err());
}

#[test]
fn der_lengths_are_bounded_and_validated() {
    let der = element(0x30, &element(0x02, b"\x01"));
    assert_eq!(read_element(&der).unwrap().tag, 0x30);
    assert!(read_element(&[0x30, 0x82, 0x00]).is_none());
}

#[test]
fn p256_signature_verification_accepts_valid_and_rejects_invalid() {
    use p256::ecdsa::{
        Signature, SigningKey,
        signature::{Signer, Verifier},
    };

    let signing_key = SigningKey::from_slice(&[7u8; 32]).unwrap();
    let tbs = b"bounded-x509-tbs";
    let signature: Signature = signing_key.sign(tbs);
    let der_signature = signature.to_der();
    let verifying_key = signing_key.verifying_key();

    verifying_key
        .verify(tbs, &der_signature)
        .expect("valid P-256 signature");
    let mut bad_der = der_signature.as_bytes().to_vec();
    let last = bad_der.len() - 1;
    bad_der[last] ^= 1;
    let bad_signature = p256::ecdsa::DerSignature::try_from(bad_der.as_slice()).unwrap();
    assert!(verifying_key.verify(tbs, &bad_signature).is_err());
}

#[test]
fn rejects_wrong_hostname_and_not_yet_valid_certificates() {
    let mut cert = Certificate::empty(b"leaf");
    cert.not_before = 300;
    cert.not_after = 500;
    cert.dns_names[0] = Some(DnsName {
        bytes: b"example.test",
    });
    assert_eq!(
        validate_chain(&[cert], &[&b"root"[..]], "example.test", 200),
        Err(Error::CertificateNotYetValid)
    );
    cert.not_before = 100;
    assert_eq!(
        validate_chain(&[cert], &[&b"root"[..]], "wrong.test", 200),
        Err(Error::HostnameMismatch)
    );
}

#[test]
fn rejects_untrusted_root_and_issuer_mismatch() {
    let mut leaf = Certificate::empty(b"leaf");
    leaf.subject = b"leaf-subject";
    leaf.issuer = b"issuer-subject";
    leaf.not_before = 100;
    leaf.not_after = 500;
    leaf.dns_names[0] = Some(DnsName {
        bytes: b"example.test",
    });
    let mut intermediate = Certificate::empty(b"intermediate");
    intermediate.subject = b"different-subject";
    intermediate.issuer = b"root-subject";
    assert_eq!(
        validate_chain(
            &[leaf, intermediate],
            &[&b"root-subject"[..]],
            "example.test",
            200,
        ),
        Err(Error::UntrustedCertificate)
    );
    intermediate.subject = b"issuer-subject";
    assert_eq!(
        validate_chain(
            &[leaf, intermediate],
            &[&b"untrusted-root"[..]],
            "example.test",
            200,
        ),
        Err(Error::UntrustedCertificate)
    );
}
