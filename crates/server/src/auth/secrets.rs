//! Passwords, session tokens and second factor codes.

use std::sync::LazyLock;

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use chacha20poly1305::{
    ChaCha20Poly1305, Nonce,
    aead::{Aead, Generate, KeyInit, Payload},
};
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;
use totp_rs::{Builder, Secret, Totp};
use uuid::Uuid;

use crate::error::{ApiError, Result};

/// Each hash uses about 19 MiB, so a burst of sign-ins waits instead of exhausting memory.
static HASHING: Semaphore = Semaphore::const_new(HASHES);
const HASHES: usize = 4;

/// Compared when the email is unknown, so both cases take the same time.
static UNKNOWN: LazyLock<String> = LazyLock::new(|| hash("unknown person").unwrap_or_default());

fn hash(password: &str) -> Result<String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|h| h.to_string())
        .map_err(|_| ApiError::Internal("password hashing"))
}

pub async fn hash_password(password: String) -> Result<String> {
    blocking(move || hash(&password)).await?
}

pub async fn verify_password(password: String, stored: Option<String>) -> Result<bool> {
    blocking(move || {
        let known = stored.is_some();
        let stored = stored.unwrap_or_else(|| UNKNOWN.clone());
        let matches = PasswordHash::new(&stored)
            .is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok());
        known && matches
    })
    .await
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    let permit = HASHING.acquire().await.map_err(|_| ApiError::Internal("hashing closed"))?;
    // The permit travels with the work, which continues even if the client disconnects.
    let work = move || {
        let _permit = permit;
        work()
    };
    tokio::task::spawn_blocking(work).await.map_err(|_| ApiError::Internal("hashing task"))
}

/// Returns the token for the browser and the hash for the database.
pub fn new_token() -> (String, Vec<u8>) {
    let token = hex(&rand::random::<[u8; 32]>());
    let hash = token_hash(&token);
    (token, hash)
}

/// A token that says where to look for it: `place.secret`.
pub fn new_token_of(place: &str) -> (String, Vec<u8>) {
    let (secret, _) = new_token();
    let token = format!("{place}.{secret}");
    let hash = token_hash(&token);
    (token, hash)
}

pub fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Encrypts second factor secrets, bound to their owner so they cannot be swapped.
#[derive(Clone)]
pub struct Vault(ChaCha20Poly1305);

impl Vault {
    pub fn new(key: [u8; 32]) -> Self {
        Self(ChaCha20Poly1305::new(&key.into()))
    }

    pub fn seal(&self, owner: Uuid, secret: &[u8]) -> Result<Vec<u8>> {
        let nonce = Nonce::generate();
        let sealed = self
            .0
            .encrypt(&nonce, Payload { msg: secret, aad: owner.as_bytes() })
            .map_err(|_| ApiError::Internal("encryption"))?;
        Ok([nonce.as_slice(), &sealed].concat())
    }

    pub fn open(&self, owner: Uuid, sealed: &[u8]) -> Result<Vec<u8>> {
        let (nonce, message) = sealed.split_first_chunk::<12>().ok_or(ApiError::Internal("sealed secret"))?;
        self.0
            .decrypt(&Nonce::from(*nonce), Payload { msg: message, aad: owner.as_bytes() })
            .map_err(|_| ApiError::Internal("decryption"))
    }
}

pub fn totp(secret: impl Into<Secret>, email: &str) -> Result<Totp> {
    Builder::new()
        .with_secret(secret)
        .with_account_name(email)
        .with_issuer(Some("Aedes Vision"))
        .build()
        .map_err(|_| ApiError::Internal("second factor"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn passwords_are_hashed_and_verified() {
        let stored = hash_password("correcta".into()).await.unwrap();
        assert!(stored.starts_with("$argon2id$"));
        assert!(verify_password("correcta".into(), Some(stored.clone())).await.unwrap());
        assert!(!verify_password("otra".into(), Some(stored)).await.unwrap());
        assert!(!verify_password("unknown person".into(), None).await.unwrap());
    }

    #[test]
    fn a_sealed_secret_only_opens_for_its_owner() {
        let vault = Vault::new([7; 32]);
        let (owner, other) = (Uuid::now_v7(), Uuid::now_v7());
        let sealed = vault.seal(owner, b"secret").unwrap();
        assert_eq!(vault.open(owner, &sealed).unwrap(), b"secret");
        assert!(vault.open(other, &sealed).is_err());
    }

    #[tokio::test]
    async fn disconnecting_does_not_free_the_hashing_limit() {
        let (finish, wait) = std::sync::mpsc::channel::<()>();
        let (start, started) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(blocking(move || start.send(()).is_ok() && wait.recv().is_ok()));
        started.await.unwrap();
        task.abort();
        assert!(task.await.is_err());
        assert!(HASHING.available_permits() < HASHES, "the work still runs, so it still counts");
        assert!(finish.send(()).is_ok());
    }
}
