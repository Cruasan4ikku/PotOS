use super::*;

pub struct Aead128Gcm {
    cipher: aes_gcm::Aes128Gcm,
    sequence: u64,
}

impl Aead128Gcm {
    pub fn new(key: &[u8; 16]) -> Result<Self, Error> {
        use aes_gcm::{Aes128Gcm, KeyInit};
        Ok(Self {
            cipher: Aes128Gcm::new(&aes_gcm::Key::<Aes128Gcm>::from(*key)),
            sequence: 0,
        })
    }

    pub fn seal(
        &mut self,
        associated_data: &[u8],
        plaintext: &[u8],
        output: &mut [u8],
    ) -> Result<usize, Error> {
        if plaintext.len() > TLS_MAX_PLAINTEXT_LENGTH || output.len() < plaintext.len() + 16 {
            return Err(Error::InvalidLength);
        }
        if self.sequence == u64::MAX {
            return Err(Error::SequenceLimit);
        }
        use aes_gcm::aead::{Aead, Payload};
        let nonce = nonce_for_sequence(self.sequence);
        let ciphertext = self
            .cipher
            .encrypt(
                &aes_gcm::Nonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad: associated_data,
                },
            )
            .map_err(|_| Error::AuthenticationFailed)?;
        if ciphertext.len() > output.len() {
            return Err(Error::InvalidLength);
        }
        output[..ciphertext.len()].copy_from_slice(&ciphertext);
        self.sequence = self.sequence.wrapping_add(1);
        Ok(ciphertext.len())
    }

    pub fn open(
        &mut self,
        associated_data: &[u8],
        ciphertext: &[u8],
        output: &mut [u8],
    ) -> Result<usize, Error> {
        if ciphertext.len() < 16
            || ciphertext.len() > TLS_MAX_CIPHERTEXT_LENGTH
            || output.len() + 16 < ciphertext.len()
        {
            return Err(Error::InvalidLength);
        }
        if self.sequence == u64::MAX {
            return Err(Error::SequenceLimit);
        }
        use aes_gcm::aead::{Aead, Payload};
        let nonce = nonce_for_sequence(self.sequence);
        let plaintext = self
            .cipher
            .decrypt(
                &aes_gcm::Nonce::from(nonce),
                Payload {
                    msg: ciphertext,
                    aad: associated_data,
                },
            )
            .map_err(|_| Error::AuthenticationFailed)?;
        if plaintext.len() > output.len() {
            return Err(Error::InvalidLength);
        }
        output[..plaintext.len()].copy_from_slice(&plaintext);
        self.sequence = self.sequence.wrapping_add(1);
        Ok(plaintext.len())
    }
}

fn nonce_for_sequence(sequence: u64) -> [u8; 12] {
    let mut nonce = [0; 12];
    nonce[4..12].copy_from_slice(&sequence.to_be_bytes());
    nonce
}
