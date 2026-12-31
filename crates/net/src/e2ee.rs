use chacha20poly1305::aead::{Aead, KeyInit, OsRng, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use sha2::{Digest, Sha256};
use x25519_dalek::{EphemeralSecret, PublicKey};

const KDF_DOMAIN: &[u8] = b"squadtalk-e2ee-v1:";
const SAS_DOMAIN: &[u8] = b"squadtalk-sas-v1:";

pub struct E2eeKeypair {
    secret: EphemeralSecret,
    public: PublicKey,
}

impl E2eeKeypair {
    pub fn generate() -> Self {
        let secret = EphemeralSecret::random_from_rng(OsRng);
        let public = PublicKey::from(&secret);
        Self { secret, public }
    }

    pub fn public_bytes(&self) -> [u8; 32] {
        self.public.to_bytes()
    }

    pub fn into_session(self, peer_public_bytes: [u8; 32]) -> E2eeSession {
        let peer_pub = PublicKey::from(peer_public_bytes);
        let local_bytes = self.public.to_bytes();
        let shared = self.secret.diffie_hellman(&peer_pub);

        let (first, second) = if local_bytes <= peer_public_bytes {
            (&local_bytes, &peer_public_bytes)
        } else {
            (&peer_public_bytes, &local_bytes)
        };

        let mut hasher = Sha256::new();
        hasher.update(KDF_DOMAIN);
        hasher.update(shared.as_bytes());
        hasher.update(first);
        hasher.update(second);
        let key_bytes: [u8; 32] = hasher.finalize().into();

        let mut sas_hasher = Sha256::new();
        sas_hasher.update(SAS_DOMAIN);
        sas_hasher.update(key_bytes);
        let sas_digest = sas_hasher.finalize();
        let safety_code = format!(
            "{:02X}{:02X}-{:02X}",
            sas_digest[0], sas_digest[1], sas_digest[2]
        );

        E2eeSession {
            cipher: ChaCha20Poly1305::new(Key::from_slice(&key_bytes)),
            safety_code,
        }
    }
}

pub struct E2eeSession {
    cipher: ChaCha20Poly1305,
    safety_code: String,
}

impl E2eeSession {
    pub fn safety_code(&self) -> &str {
        &self.safety_code
    }

    fn make_nonce(sender_id: u32, seq: u64) -> [u8; 12] {
        let mut n = [0u8; 12];
        n[0..4].copy_from_slice(&sender_id.to_be_bytes());
        n[4..12].copy_from_slice(&seq.to_be_bytes());
        n
    }

    pub fn encrypt_frame(
        &self,
        sender_id: u32,
        seq: u64,
        opus_frame: &[u8],
    ) -> Result<Vec<u8>, ()> {
        let nonce_bytes = Self::make_nonce(sender_id, seq);
        let payload = Payload {
            msg: opus_frame,
            aad: &nonce_bytes,
        };
        self.cipher
            .encrypt(Nonce::from_slice(&nonce_bytes), payload)
            .map_err(|_| ())
    }

    pub fn decrypt_frame(
        &self,
        sender_id: u32,
        seq: u64,
        ciphertext: &[u8],
    ) -> Result<Vec<u8>, ()> {
        let nonce_bytes = Self::make_nonce(sender_id, seq);
        let payload = Payload {
            msg: ciphertext,
            aad: &nonce_bytes,
        };
        self.cipher
            .decrypt(Nonce::from_slice(&nonce_bytes), payload)
            .map_err(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e2ee_roundtrip_and_matching_sas() {
        let alice = E2eeKeypair::generate();
        let bob = E2eeKeypair::generate();
        let a_pub = alice.public_bytes();
        let b_pub = bob.public_bytes();

        let s_alice = alice.into_session(b_pub);
        let s_bob = bob.into_session(a_pub);
        assert_eq!(s_alice.safety_code(), s_bob.safety_code());

        let frame = b"fake-opus-20ms-frame";
        let ct = s_alice.encrypt_frame(7, 42, frame).expect("encrypt");
        assert_ne!(ct.as_slice(), frame);
        let pt = s_bob.decrypt_frame(7, 42, &ct).expect("decrypt");
        assert_eq!(pt.as_slice(), frame);
    }

    #[test]
    fn e2ee_rejects_tampering_and_wrong_seq() {
        let alice = E2eeKeypair::generate();
        let bob = E2eeKeypair::generate();
        let (a_pub, b_pub) = (alice.public_bytes(), bob.public_bytes());
        let s_alice = alice.into_session(b_pub);
        let s_bob = bob.into_session(a_pub);

        let mut ct = s_alice.encrypt_frame(1, 100, b"audio").unwrap();
        assert!(s_bob.decrypt_frame(1, 101, &ct).is_err());
        assert!(s_bob.decrypt_frame(2, 100, &ct).is_err());
        ct[0] ^= 0xFF;
        assert!(s_bob.decrypt_frame(1, 100, &ct).is_err());
    }
}
