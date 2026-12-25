#[path = "x509/parser.rs"]
mod parser;
#[cfg(test)]
#[path = "x509/tests.rs"]
mod tests;
#[path = "x509/validation.rs"]
mod validation;

pub use parser::parse_der_certificate;
pub use validation::{dns_name_matches, validate_chain};

pub const MAX_DER_LENGTH: usize = 16 * 1024;
pub const MAX_DNS_NAMES: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Truncated,
    InvalidLength,
    InvalidDer,
    UnsupportedCertificate,
    CertificateExpired,
    CertificateNotYetValid,
    HostnameMismatch,
    UntrustedCertificate,
    SignatureVerificationUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DnsName<'a> {
    pub bytes: &'a [u8],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Certificate<'a> {
    pub der: &'a [u8],
    pub tbs_der: &'a [u8],
    pub spki: &'a [u8],
    pub signature_algorithm: &'a [u8],
    pub signature: &'a [u8],
    pub issuer: &'a [u8],
    pub subject: &'a [u8],
    pub not_before: u64,
    pub not_after: u64,
    pub dns_names: [Option<DnsName<'a>>; MAX_DNS_NAMES],
}

impl<'a> Certificate<'a> {
    pub const fn empty(der: &'a [u8]) -> Self {
        Self {
            der,
            tbs_der: &[],
            spki: &[],
            signature_algorithm: &[],
            signature: &[],
            issuer: &[],
            subject: &[],
            not_before: 0,
            not_after: 0,
            dns_names: [None; MAX_DNS_NAMES],
        }
    }

    pub fn dns_name_matches(&self, hostname: &str) -> bool {
        let hostname = hostname.as_bytes();
        for name in self.dns_names.iter().flatten() {
            if dns_name_matches(name.bytes, hostname) {
                return true;
            }
        }
        false
    }
}
