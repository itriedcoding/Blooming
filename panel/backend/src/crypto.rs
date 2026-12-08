use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use rand::RngCore;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::error::{ApiError, ApiResult};

pub fn sha256_hex(value: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value);
    hex::encode(hasher.finalize())
}

pub fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buffer);
    hex::encode(buffer)
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.ct_eq(b).into()
}

/// Argon2id password hashing. CPU heavy, call from `spawn_blocking` in async code.
pub fn hash_password_blocking(password: &str) -> ApiResult<String> {
    if password.len() < 8 {
        return Err(ApiError::validation(
            "password must be at least 8 characters",
        ));
    }
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|err| ApiError::internal(format!("unable to hash password: {err}")))
}

pub fn verify_password_blocking(hash: &str, password: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

/// Encrypts node daemon tokens so a database dump does not leak node control.
pub struct Encryptor {
    cipher: ChaCha20Poly1305,
}

impl Encryptor {
    pub fn new(master_key: &[u8; 32]) -> Self {
        // Domain separate the node token key from the app key.
        let mut hasher = Sha256::new();
        hasher.update(master_key);
        hasher.update(b"blooming.node-token.v1");
        let key = hasher.finalize();
        Self {
            cipher: ChaCha20Poly1305::new(&key),
        }
    }

    pub fn encrypt(&self, plaintext: &str) -> ApiResult<String> {
        let mut nonce_bytes = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = self
            .cipher
            .encrypt(nonce, plaintext.as_bytes())
            .map_err(|_| ApiError::internal("unable to encrypt node token"))?;
        let mut combined = Vec::with_capacity(12 + ciphertext.len());
        combined.extend_from_slice(&nonce_bytes);
        combined.extend_from_slice(&ciphertext);
        Ok(base64::engine::general_purpose::STANDARD.encode(combined))
    }

    pub fn decrypt(&self, encoded: &str) -> ApiResult<String> {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|_| ApiError::internal("stored node token is corrupted"))?;
        if raw.len() < 13 {
            return Err(ApiError::internal("stored node token is corrupted"));
        }
        let (nonce_bytes, ciphertext) = raw.split_at(12);
        let plaintext = self
            .cipher
            .decrypt(Nonce::from_slice(nonce_bytes), ciphertext)
            .map_err(|_| ApiError::internal("unable to decrypt node token"))?;
        String::from_utf8(plaintext)
            .map_err(|_| ApiError::internal("stored node token is corrupted"))
    }
}

/// API tokens are shown once and stored as SHA-256.
pub fn new_api_key() -> (String, String, String) {
    let identifier = random_hex(4);
    let secret = random_hex(24);
    let token = format!("{identifier}.{secret}");
    (identifier, token.clone(), sha256_hex(secret.as_bytes()))
}

pub fn new_node_token() -> String {
    format!("blm_{}", random_hex(32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_verifies_passwords() {
        let hash = hash_password_blocking("correct horse battery").unwrap();
        assert!(verify_password_blocking(&hash, "correct horse battery"));
        assert!(!verify_password_blocking(&hash, "wrong password"));
    }

    #[test]
    fn encrypts_round_trip() {
        let encryptor = Encryptor::new(&[7u8; 32]);
        let token = "blm_abcdef012345";
        let encrypted = encryptor.encrypt(token).unwrap();
        assert_ne!(encrypted, token);
        assert_eq!(encryptor.decrypt(&encrypted).unwrap(), token);
    }

    #[test]
    fn api_keys_have_identifier_prefix() {
        let (identifier, token, hash) = new_api_key();
        assert!(token.starts_with(&identifier));
        assert_eq!(
            hash,
            sha256_hex(token.split('.').nth(1).unwrap().as_bytes())
        );
    }
}
