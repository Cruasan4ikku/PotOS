use super::parser::read_element;
use super::{Certificate, Error};

pub fn dns_name_matches(pattern: &[u8], hostname: &[u8]) -> bool {
    if pattern == &b"*"[..] {
        return false;
    }
    if let Some(suffix) = pattern.strip_prefix(&b"*."[..]) {
        let dot = hostname.iter().position(|byte| *byte == b'.');
        if let Some(dot) = dot {
            return hostname
                .as_ref()
                .get(dot + 1..)
                .is_some_and(|host_suffix| host_suffix == suffix);
        }
        return false;
    }
    pattern.eq_ignore_ascii_case(hostname)
}

pub fn validate_chain(
    chain: &[Certificate<'_>],
    trust_subjects: &[&[u8]],
    hostname: &str,
    now: u64,
) -> Result<(), Error> {
    let Some(leaf) = chain.first() else {
        return Err(Error::UntrustedCertificate);
    };
    if now < leaf.not_before {
        return Err(Error::CertificateNotYetValid);
    }
    if now > leaf.not_after {
        return Err(Error::CertificateExpired);
    }
    if !leaf.dns_name_matches(hostname) {
        return Err(Error::HostnameMismatch);
    }

    let root = chain.last().ok_or(Error::UntrustedCertificate)?;
    if !trust_subjects
        .iter()
        .any(|trusted| root.subject == *trusted)
    {
        return Err(Error::UntrustedCertificate);
    }
    for pair in chain.windows(2) {
        if pair[0].issuer != pair[1].subject {
            return Err(Error::UntrustedCertificate);
        }
        verify_certificate_signature(&pair[0], &pair[1])?;
    }
    Ok(())
}

const SHA256_WITH_RSA_OID: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0B];
const RSA_PUBLIC_KEY_OID: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01];
const ECDSA_SHA256_OID: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x02];
const EC_PUBLIC_KEY_OID: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01];
const P256_CURVE_OID: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07];

fn verify_certificate_signature(
    certificate: &Certificate<'_>,
    issuer: &Certificate<'_>,
) -> Result<(), Error> {
    if certificate.signature_algorithm == SHA256_WITH_RSA_OID {
        verify_rsa_sha256(certificate, issuer)
    } else if certificate.signature_algorithm == ECDSA_SHA256_OID {
        verify_ecdsa_p256_sha256(certificate, issuer)
    } else {
        Err(Error::UnsupportedCertificate)
    }
}

fn verify_rsa_sha256(certificate: &Certificate<'_>, issuer: &Certificate<'_>) -> Result<(), Error> {
    use rsa::pkcs1v15::VerifyingKey;
    use rsa::{RsaPublicKey, pkcs1::RsaPublicKey as Pkcs1RsaPublicKey};
    use sha2::{Digest, Sha256};

    let (alg_oid, _curve_oid, key_bit_string) =
        parse_spki(issuer.spki).ok_or(Error::UnsupportedCertificate)?;
    if alg_oid != RSA_PUBLIC_KEY_OID {
        return Err(Error::UnsupportedCertificate);
    }
    let rsa_der = key_bit_string.strip_prefix(&[0]).ok_or(Error::InvalidDer)?;
    let pkcs1 = Pkcs1RsaPublicKey::try_from(rsa_der).map_err(|_| Error::InvalidDer)?;
    let public_key = RsaPublicKey::new(
        rsa::BigUint::from_bytes_be(pkcs1.modulus.as_bytes()),
        rsa::BigUint::from_bytes_be(pkcs1.public_exponent.as_bytes()),
    )
    .map_err(|_| Error::InvalidDer)?;
    let verifier = VerifyingKey::<Sha256>::new(public_key);
    let digest = Sha256::digest(certificate.tbs_der);
    let signature =
        rsa::pkcs1v15::Signature::try_from(certificate.signature).map_err(|_| Error::InvalidDer)?;
    use rsa::signature::Verifier as _;
    verifier
        .verify(&digest, &signature)
        .map_err(|_| Error::UntrustedCertificate)
}

fn verify_ecdsa_p256_sha256(
    certificate: &Certificate<'_>,
    issuer: &Certificate<'_>,
) -> Result<(), Error> {
    use p256::ecdsa::{DerSignature, VerifyingKey, signature::Verifier};

    let (alg_oid, curve_oid, key_bit_string) =
        parse_spki(issuer.spki).ok_or(Error::UnsupportedCertificate)?;
    if alg_oid != EC_PUBLIC_KEY_OID {
        return Err(Error::UnsupportedCertificate);
    }
    if curve_oid != Some(P256_CURVE_OID) {
        return Err(Error::UnsupportedCertificate);
    }
    let sec1 = key_bit_string.strip_prefix(&[0]).ok_or(Error::InvalidDer)?;
    if sec1.len() != 65 {
        return Err(Error::UnsupportedCertificate);
    }
    let verifying_key = VerifyingKey::from_sec1_bytes(sec1).map_err(|_| Error::InvalidDer)?;
    let signature = DerSignature::try_from(certificate.signature).map_err(|_| Error::InvalidDer)?;
    verifying_key
        .verify(certificate.tbs_der, &signature)
        .map_err(|_| Error::UntrustedCertificate)
}

fn parse_spki(spki: &[u8]) -> Option<(&[u8], Option<&[u8]>, &[u8])> {
    let spki_element = read_element(spki)?;
    if spki_element.tag != 0x30 {
        return None;
    }
    let algorithm = read_element(spki_element.value)?;
    if algorithm.tag != 0x30 {
        return None;
    }
    let oid = read_element(algorithm.value)?;
    if oid.tag != 0x06 {
        return None;
    }
    let curve_oid = match read_element(oid.rest) {
        Some(param) if param.tag == 0x06 => Some(param.value),
        _ => None,
    };
    let key = read_element(algorithm.rest)?;
    if key.tag != 0x03 {
        return None;
    }
    Some((oid.value, curve_oid, key.value))
}
