//! The key that protects stored API keys, passwords and answers, in the format of the Kotlin app:
//! a random file key, wrapped by a key that never leaves Android's Keystore, seals each value as
//! `v1:` and the Base64 of a 12 byte IV, the ciphertext and the tag.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use model::{Error, KeyAlias, Platform, Result};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};

use crate::files;
use crate::lock;

const PREFIX: &str = "v1:";

pub fn base64_encode(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let text: String = text.split_ascii_whitespace().collect();
    STANDARD_NO_PAD.decode(text.trim_end_matches('=')).ok()
}

/// For URLs and WebAuthn: other letters, and no padding.
pub fn base64_url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    let mut out = [0; 32];
    out.copy_from_slice(digest.as_ref());
    out
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    sha256(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| Error::Storage {
            detail: "no random numbers".into(),
        })?;
    Ok(bytes)
}

/// A random id in the form of a UUID, as the Kotlin app gave its servers.
pub fn random_id() -> Result<String> {
    let mut id = String::with_capacity(36);
    for (at, byte) in random::<16>()?.into_iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            id.push('-');
        }
        let byte = match at {
            6 => byte & 0x0f | 0x40,
            8 => byte & 0x3f | 0x80,
            _ => byte,
        };
        id.push_str(&format!("{byte:02x}"));
    }
    Ok(id)
}

fn unseal(key: &LessSafeKey, sealed: &[u8]) -> Option<Vec<u8>> {
    let (iv, rest) = sealed.split_first_chunk::<NONCE_LEN>()?;
    let mut plain = rest.to_vec();
    let length = key
        .open_in_place(Nonce::assume_unique_for_key(*iv), Aad::empty(), &mut plain)
        .ok()?
        .len();
    plain.truncate(length);
    Some(plain)
}

pub struct Secrets {
    platform: Arc<dyn Platform>,
    file: PathBuf,
    key: Mutex<Option<Arc<LessSafeKey>>>,
}

impl Secrets {
    pub fn new(platform: Arc<dyn Platform>, folder: &Path) -> Self {
        Self {
            platform,
            file: folder.join("secrets.key"),
            key: Mutex::default(),
        }
    }

    fn key(&self, create: bool) -> Result<Arc<LessSafeKey>> {
        let mut known = lock(&self.key);
        if let Some(key) = &*known {
            return Ok(key.clone());
        }
        let raw = match std::fs::read(&self.file) {
            Ok(wrapped) => match self.platform.open(KeyAlias::Servers, &wrapped) {
                // A new key serves the values entered next. The old one is kept, in case the
                // system finds its own key again.
                Err(Error::SecretsLost) if create => {
                    let older = self.older();
                    if !older.exists() {
                        files::replace(&older, &wrapped)?;
                    }
                    self.make()?
                }
                other => other?,
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if !create {
                    return Err(Error::SecretsLost);
                }
                self.make()?
            }
            Err(error) => return Err(files::failed(&error)),
        };
        let key = UnboundKey::new(&AES_256_GCM, &raw).map_err(|_| Error::SecretsLost)?;
        let key = Arc::new(LessSafeKey::new(key));
        *known = Some(key.clone());
        Ok(key)
    }

    fn make(&self) -> Result<Vec<u8>> {
        let raw = random::<32>()?.to_vec();
        files::replace(&self.file, &self.platform.seal(KeyAlias::Servers, &raw)?)?;
        Ok(raw)
    }

    fn older(&self) -> PathBuf {
        self.file.with_extension("older")
    }

    /// The key from before the system said that it was lost, if it can be read after all.
    fn older_key(&self) -> Option<LessSafeKey> {
        let wrapped = std::fs::read(self.older()).ok()?;
        let raw = self.platform.open(KeyAlias::Servers, &wrapped).ok()?;
        UnboundKey::new(&AES_256_GCM, &raw)
            .ok()
            .map(LessSafeKey::new)
    }

    pub fn seal_bytes(&self, plain: &[u8]) -> Result<Vec<u8>> {
        let key = self.key(true)?;
        let iv = random::<NONCE_LEN>()?;
        let mut sealed = Vec::with_capacity(NONCE_LEN + plain.len() + 16);
        sealed.extend_from_slice(plain);
        key.seal_in_place_append_tag(Nonce::assume_unique_for_key(iv), Aad::empty(), &mut sealed)
            .map_err(|_| Error::Storage {
                detail: "a value could not be sealed".into(),
            })?;
        sealed.splice(0..0, iv);
        Ok(sealed)
    }

    pub fn open_bytes(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        let key = self.key(false)?;
        unseal(&key, sealed)
            .or_else(|| unseal(&self.older_key()?, sealed))
            .ok_or(Error::SecretsLost)
    }

    pub fn seal(&self, plain: &str) -> Result<String> {
        let sealed = self.seal_bytes(plain.as_bytes())?;
        Ok(format!("{PREFIX}{}", base64_encode(&sealed)))
    }

    /// The Kotlin app kept a value without the prefix as it was, so it is one here too.
    pub fn open(&self, envelope: &str) -> Result<String> {
        let Some(sealed) = envelope.strip_prefix(PREFIX) else {
            return Ok(envelope.to_owned());
        };
        let sealed = base64_decode(sealed).ok_or(Error::SecretsLost)?;
        String::from_utf8(self.open_bytes(&sealed)?).map_err(|_| Error::SecretsLost)
    }
}
