//! Random strings, passwords, encrypted database fields and sign-in tokens. The formats are those of the Go version,
//! so that its databases, API keys and passwords keep working.

use std::io::{self, Read};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use rand::RngExt;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

const LETTERS_AND_DIGITS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// A secret random string of letters and digits.
pub fn random_string(length: usize) -> String {
    random_from(length, LETTERS_AND_DIGITS)
}

/// A secret random string of the given (ASCII) characters.
pub fn random_from(length: usize, characters: &str) -> String {
    let characters = characters.as_bytes();
    let mut rng = rand::rng(); // a cryptographically secure generator
    (0..length)
        .map(|_| char::from(characters[rng.random_range(0..characters.len())]))
        .collect()
}

/// `USERID.` and 40 random characters.
pub fn new_api_key(user_id: &str) -> String {
    format!("{user_id}.{}", random_string(40))
}

/// The hash of an API key. Cheap (cost 4), because it is checked at every request and the key is random.
pub fn hash_api_key(key: &str) -> anyhow::Result<String> {
    Ok(bcrypt::hash(first_72_bytes(key), 4)?)
}

/// The hash of a password that a person chose.
pub fn hash_password(password: &str) -> anyhow::Result<String> {
    Ok(bcrypt::hash(
        first_72_bytes(password),
        bcrypt::DEFAULT_COST - 2,
    )?) // 10, as before
}

/// Compares an API key or a password with its hash.
pub fn check_hash(secret: &str, hash: &str) -> bool {
    !hash.is_empty() && bcrypt::verify(first_72_bytes(secret), hash).unwrap_or(false)
}

/// bcrypt never looks at more.
fn first_72_bytes(text: &str) -> &[u8] {
    &text.as_bytes()[..text.len().min(72)]
}

/// Encrypts a database field with AES-256-GCM: base64 of the nonce and the encrypted text. The key has 32 characters.
pub fn encrypt(text: &str, key: &str) -> anyhow::Result<String> {
    let nonce: [u8; 12] = rand::rng().random();
    let sealed = cipher(key)?
        .encrypt(&Nonce::from(nonce), text.as_bytes())
        .ok()
        .context("encryption failed")?;
    Ok(STANDARD.encode([&nonce[..], &sealed].concat()))
}

pub fn decrypt(encrypted: &str, key: &str) -> anyhow::Result<String> {
    let bytes = STANDARD.decode(encrypted)?;
    if bytes.len() < 12 {
        bail!("the encrypted text is too short");
    }
    let (nonce, sealed) = bytes.split_at(12);
    let text = cipher(key)?
        .decrypt(&Nonce::try_from(nonce)?, sealed)
        .ok()
        .context("message authentication failed")?;
    Ok(String::from_utf8(text)?)
}

fn cipher(key: &str) -> anyhow::Result<Aes256Gcm> {
    Aes256Gcm::new_from_slice(key.as_bytes())
        .ok()
        .context("the encryption key must have 32 characters")
}

/// Makes a signed token (JWT, HS256) that is valid for `seconds`.
pub fn sign_token(mut claims: Map<String, Value>, secret: &str, seconds: i64) -> String {
    claims.insert(
        "exp".into(),
        (chrono::Utc::now().timestamp() + seconds).into(),
    );
    let part = |v: &Value| URL_SAFE_NO_PAD.encode(v.to_string());
    let text = format!(
        "{}.{}",
        part(&json!({"alg": "HS256", "typ": "JWT"})),
        part(&claims.into())
    );
    let signature = URL_SAFE_NO_PAD.encode(mac(&text, secret).finalize().into_bytes());
    format!("{text}.{signature}")
}

/// What a token says, without checking it: to find out whose secret must have signed it.
pub fn read_token_unchecked(token: &str) -> Option<Map<String, Value>> {
    let claims = URL_SAFE_NO_PAD.decode(token.split('.').nth(1)?).ok()?;
    serde_json::from_slice(&claims).ok()
}

/// What a token says, if `secret` signed it and it has not expired.
pub fn check_token(token: &str, secret: &str) -> Option<Map<String, Value>> {
    let (text, signature) = token.rsplit_once('.')?;
    let header: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(text.split('.').next()?).ok()?).ok()?;
    if header["alg"] != "HS256" || secret.is_empty() {
        return None;
    }
    mac(text, secret)
        .verify_slice(&URL_SAFE_NO_PAD.decode(signature).ok()?)
        .ok()?;
    let claims = read_token_unchecked(token)?;
    (claims.get("exp")?.as_f64()? > chrono::Utc::now().timestamp() as f64).then_some(claims)
}

fn mac(text: &str, secret: &str) -> Hmac<Sha256> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes())
        .expect("HMAC takes keys of any length");
    mac.update(text.as_bytes());
    mac
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

/// The same for a file of any size.
pub fn sha256_hex_of(mut data: impl Read) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut part = vec![0; 64 * 1024];
    loop {
        match data.read(&mut part) {
            Ok(0) => return Ok(hex::encode(hash.finalize())),
            Ok(size) => hash.update(&part[..size]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "hZD6RwYxrcQ7CS4lRxjdKI7thWp3jg48";

    #[test]
    fn encryption() {
        let e = encrypt("secret ü", KEY).unwrap();
        assert_ne!(e, encrypt("secret ü", KEY).unwrap());
        assert_eq!(decrypt(&e, KEY).unwrap(), "secret ü");
        assert!(decrypt(&e, &KEY.replace('h', "H")).is_err());
        assert!(decrypt("AAAA", KEY).is_err());
        assert!(encrypt("x", "short").is_err());
    }

    #[test]
    fn hashes() {
        let key = new_api_key("JD");
        assert!(key.starts_with("JD.") && key.len() == 43);
        let hash = hash_api_key(&key).unwrap();
        assert!(check_hash(&key, &hash));
        assert!(!check_hash("JD.x", &hash) && !check_hash("", ""));
        // Made by Go's bcrypt
        assert!(check_hash(
            "allmine",
            "$2a$10$XajjQvNhvvRt5GSeFk1xFeyqRrsxkhBkUiQeg0dt.wU1qD4aFDcga"
        ));
    }

    #[test]
    fn tokens() {
        let claims = json!({"id": "abc"}).as_object().unwrap().clone();
        let t = sign_token(claims.clone(), "s1", 60);
        assert_eq!(check_token(&t, "s1").unwrap()["id"], "abc");
        assert!(check_token(&t, "s2").is_none());
        assert!(check_token(&sign_token(claims, "s1", -1), "s1").is_none());
        let none = format!(
            "{}.{}.",
            URL_SAFE_NO_PAD.encode(r#"{"alg":"none"}"#),
            t.split('.').nth(1).unwrap()
        );
        assert!(check_token(&none, "s1").is_none());
    }
}
