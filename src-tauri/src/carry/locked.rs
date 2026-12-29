//! The locked file, and the secrets that open it. docs/settings-format.md, "The locked file".
//!
//! Everything that leaves this computer goes through [`Key::seal`], and everything that comes
//! back goes through [`LockedFile::read`] and [`Key::open`]. The file sits in a mailbox, where
//! the mail provider and anybody who gets into the account can read it and change it, so it is
//! treated as hostile until it has opened: its limits are checked before a key is derived, and
//! what the header says is authenticated along with the contents.
//!
//! No error here says anything of a code, a password, a key or the contents.

use std::num::NonZeroU32;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use rand::{rngs::OsRng, RngCore};
use ring::{aead, pbkdf2};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::accounts::credentials::Secret;

/// The version this app reads and writes.
pub const VERSION: u64 = 1;

const MARK: &str = "settings";
const KDF: &str = "pbkdf2-sha256";
const CIPHER: &str = "aes-256-gcm";

/// The rounds a new key is made with.
pub(super) const ROUNDS: u32 = 600_000;

/// The rounds a file may ask for. Under this a code could be guessed at, and over it a file
/// somebody put there would keep this computer busy for minutes.
const ROUNDS_ALLOWED: std::ops::RangeInclusive<u32> = 100_000..=5_000_000;

const SALT_BYTES: usize = 16;

/// Longer than any salt anybody writes, and short enough that a file cannot make it a burden.
const SALT_LIMIT: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LockError {
    /// Some other file. To be left alone.
    #[error("this is not a Halcyon settings file")]
    NotSettings,

    /// To be left alone too, and never written over.
    #[error("the settings were written by a newer version of Halcyon")]
    Newer,

    #[error("the settings file is damaged")]
    Damaged,

    /// The wrong code, or contents that were changed. The two cannot be told apart.
    #[error("the settings file does not open with this code or password")]
    DoesNotOpen,
}

/* --------------------------------------------------------------------------------- secrets */

/// What a file is locked with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lock {
    /// A recovery code: a mailbox or Drive.
    Code,
    /// A password the user chose: a backup.
    Password,
}

impl Lock {
    fn name(self) -> &'static str {
        match self {
            Lock::Code => "code",
            Lock::Password => "password",
        }
    }
}

/// The letters and digits of a recovery code. Without I, L, O and U, which are misread.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

const CODE_LENGTH: usize = 24;

/// A recovery code: 24 characters, in capitals, without the dashes it is shown with.
#[derive(Debug, Clone)]
pub struct RecoveryCode(Secret);

impl RecoveryCode {
    /// A new one, of 120 random bits.
    pub fn random() -> Self {
        let mut bytes = [0u8; CODE_LENGTH];
        OsRng.fill_bytes(&mut bytes);

        // 32 letters, so five bits of each byte choose one and all are as likely.
        let code: String = bytes
            .iter()
            .map(|byte| ALPHABET[usize::from(byte & 31)] as char)
            .collect();

        Self(Secret::new(code))
    }

    /// Reads one as somebody typed it. `None` if it cannot be a code at all.
    pub fn typed(text: &str) -> Option<Self> {
        let mut code = String::with_capacity(CODE_LENGTH);

        for character in text.chars() {
            if character.is_whitespace() || is_dash(character) {
                continue;
            }

            let character = match character.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            };

            if !character.is_ascii() || !ALPHABET.contains(&(character as u8)) {
                return None;
            }

            code.push(character);
        }

        (code.len() == CODE_LENGTH).then(|| Self(Secret::new(code)))
    }

    /// In fours, for the user to write down.
    pub fn shown(&self) -> String {
        let mut shown = String::with_capacity(CODE_LENGTH + CODE_LENGTH / 4);

        for (index, character) in self.0.expose().chars().enumerate() {
            if index > 0 && index % 4 == 0 {
                shown.push('-');
            }
            shown.push(character);
        }

        shown
    }

    /// For the Credential Manager, and nothing else.
    pub fn secret(&self) -> &Secret {
        &self.0
    }
}

impl PartialEq for RecoveryCode {
    fn eq(&self, other: &Self) -> bool {
        self.0.expose() == other.0.expose()
    }
}

impl Eq for RecoveryCode {}

/// Any kind of dash: a code copied out of a letter or a chat has had its hyphens "improved".
fn is_dash(character: char) -> bool {
    matches!(
        character,
        '-' | '\u{ad}' | '\u{2010}'
            ..='\u{2015}' | '\u{2212}' | '\u{fe58}' | '\u{fe63}' | '\u{ff0d}'
    )
}

/// The password of a backup file, in NFC.
#[derive(Debug, Clone)]
pub struct Password(Secret);

impl Password {
    /// The fewest characters a new one may have.
    pub const SHORTEST: usize = 8;

    /// As it was typed. An accented letter can be typed as one character or as two, and the
    /// same password has to open the file on both computers.
    pub fn typed(text: &str) -> Self {
        Self(Secret::new(text.nfc().collect::<String>()))
    }

    /// Whether it is long enough to lock a new file with. Not asked of one that opens a file.
    pub fn is_long_enough(&self) -> bool {
        self.0.expose().chars().count() >= Self::SHORTEST
    }
}

/// Either of the two.
#[derive(Debug, Clone)]
pub enum Opener {
    Code(RecoveryCode),
    Password(Password),
}

impl Opener {
    fn lock(&self) -> Lock {
        match self {
            Opener::Code(_) => Lock::Code,
            Opener::Password(_) => Lock::Password,
        }
    }

    fn expose(&self) -> &str {
        match self {
            Opener::Code(code) => code.0.expose(),
            Opener::Password(password) => password.0.expose(),
        }
    }
}

/* -------------------------------------------------------------------------------- the file */

/// A settings file that has been read and not opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedFile {
    halcyon: String,
    version: u64,
    lock: Lock,
    kdf: String,
    rounds: u32,
    /// As it is written, because that is what is authenticated.
    salt: String,
    cipher: String,
    nonce: String,
    data: String,
}

impl LockedFile {
    /// Reads the outside of a file, and refuses it here if no key should be derived for it.
    pub fn read(bytes: &[u8]) -> Result<Self, LockError> {
        let value: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|_| LockError::NotSettings)?;

        if value.get("halcyon").and_then(|mark| mark.as_str()) != Some(MARK) {
            return Err(LockError::NotSettings);
        }

        // Before anything else is asked of it: a newer version may have changed all the rest.
        match value.get("version").and_then(serde_json::Value::as_u64) {
            Some(VERSION) => {}
            Some(version) if version > VERSION => return Err(LockError::Newer),
            _ => return Err(LockError::Damaged),
        }

        let file: Self = serde_json::from_value(value).map_err(|_| LockError::Damaged)?;

        if file.kdf != KDF || file.cipher != CIPHER || !ROUNDS_ALLOWED.contains(&file.rounds) {
            return Err(LockError::Damaged);
        }

        // So that a broken file is known for one before any code is tried on it.
        let length = |text: &str| STANDARD.decode(text).map(|bytes| bytes.len());
        let whole = length(&file.salt)
            .is_ok_and(|length| (SALT_BYTES..=SALT_LIMIT).contains(&length))
            && length(&file.nonce) == Ok(aead::NONCE_LEN)
            && length(&file.data).is_ok_and(|length| length >= aead::MAX_TAG_LEN);
        if !whole {
            return Err(LockError::Damaged);
        }

        Ok(file)
    }

    /// What a file says it is locked with, whether or not the rest of it can be read.
    pub fn claimed_lock(bytes: &[u8]) -> Option<Lock> {
        let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        if value.get("halcyon").and_then(|mark| mark.as_str()) != Some(MARK) {
            return None;
        }
        serde_json::from_value(value.get("lock")?.clone()).ok()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        // A struct of strings and numbers, which cannot fail to be written as JSON.
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }

    pub fn lock(&self) -> Lock {
        self.lock
    }

    /// Two files with the same salt are locked with the same code.
    pub fn salt(&self) -> &str {
        &self.salt
    }
}

/* --------------------------------------------------------------------------------- the key */

/// A key, with what it was made from except the secret.
///
/// Kept and used again, since making one takes a good part of a second on purpose.
#[derive(Clone)]
pub struct Key {
    lock: Lock,
    rounds: u32,
    salt: String,
    bytes: [u8; 32],
}

impl std::fmt::Debug for Key {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Key(redacted)")
    }
}

impl Key {
    /// A key with a salt of its own: for a new code, and for every backup.
    pub fn fresh(opener: &Opener) -> Result<Self, LockError> {
        Self::with_rounds(opener, ROUNDS)
    }

    pub(super) fn with_rounds(opener: &Opener, rounds: u32) -> Result<Self, LockError> {
        let mut salt = [0u8; SALT_BYTES];
        OsRng.fill_bytes(&mut salt);
        Self::derive(opener, STANDARD.encode(salt), rounds)
    }

    /// The key that would open `file`, if the secret is the right one.
    pub fn for_file(opener: &Opener, file: &LockedFile) -> Result<Self, LockError> {
        // A backup in the settings mailbox is not to be tried with the code, nor the other way.
        if opener.lock() != file.lock {
            return Err(LockError::DoesNotOpen);
        }

        Self::derive(opener, file.salt.clone(), file.rounds)
    }

    fn derive(opener: &Opener, salt: String, rounds: u32) -> Result<Self, LockError> {
        let salted = STANDARD.decode(&salt).map_err(|_| LockError::Damaged)?;
        if !(SALT_BYTES..=SALT_LIMIT).contains(&salted.len()) || !ROUNDS_ALLOWED.contains(&rounds) {
            return Err(LockError::Damaged);
        }

        let mut bytes = [0u8; 32];
        pbkdf2::derive(
            pbkdf2::PBKDF2_HMAC_SHA256,
            NonZeroU32::new(rounds).ok_or(LockError::Damaged)?,
            &salted,
            opener.expose().as_bytes(),
            &mut bytes,
        );

        Ok(Self {
            lock: opener.lock(),
            rounds,
            salt,
            bytes,
        })
    }

    /// Whether this key was made for a file like this one, so that no other need be derived.
    pub fn fits(&self, file: &LockedFile) -> bool {
        self.lock == file.lock && self.rounds == file.rounds && self.salt == file.salt
    }

    fn authenticated(&self) -> Vec<u8> {
        format!(
            "halcyon-settings\n{VERSION}\n{}\n{KDF}\n{}\n{}\n{CIPHER}",
            self.lock.name(),
            self.rounds,
            self.salt
        )
        .into_bytes()
    }

    fn cipher(&self) -> Result<aead::LessSafeKey, LockError> {
        aead::UnboundKey::new(&aead::AES_256_GCM, &self.bytes)
            .map(aead::LessSafeKey::new)
            .map_err(|_| LockError::Damaged)
    }

    /// Locks `contents`, with a nonce that is new every time.
    pub fn seal(&self, contents: &[u8]) -> Result<LockedFile, LockError> {
        let mut nonce = [0u8; aead::NONCE_LEN];
        OsRng.fill_bytes(&mut nonce);

        let mut data = contents.to_vec();
        self.cipher()?
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(self.authenticated()),
                &mut data,
            )
            .map_err(|_| LockError::Damaged)?;

        Ok(LockedFile {
            halcyon: MARK.into(),
            version: VERSION,
            lock: self.lock,
            kdf: KDF.into(),
            rounds: self.rounds,
            salt: self.salt.clone(),
            cipher: CIPHER.into(),
            nonce: STANDARD.encode(nonce),
            data: STANDARD.encode(data),
        })
    }

    pub fn open(&self, file: &LockedFile) -> Result<Vec<u8>, LockError> {
        if !self.fits(file) {
            return Err(LockError::DoesNotOpen);
        }

        let nonce: [u8; aead::NONCE_LEN] = STANDARD
            .decode(&file.nonce)
            .ok()
            .and_then(|nonce| nonce.try_into().ok())
            .ok_or(LockError::Damaged)?;
        let mut data = STANDARD
            .decode(&file.data)
            .map_err(|_| LockError::Damaged)?;

        let length = self
            .cipher()?
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(self.authenticated()),
                &mut data,
            )
            .map_err(|_| LockError::DoesNotOpen)?
            .len();

        data.truncate(length);
        Ok(data)
    }
}

#[cfg(test)]
#[path = "locked_tests.rs"]
mod tests;
