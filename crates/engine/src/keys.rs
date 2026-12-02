//! The keys the installer trusts for feeds.

use ed25519_dalek::VerifyingKey;

use crate::error::{Error, Result};

/// The public key of the Taco release key, as 64 hex digits.
///
/// TODO(release key): this is a placeholder. The release workflow of taco-editor generates the key
/// (`keys/release.pub` there); put its hex here, and nowhere else. While the placeholder is in place the
/// installer refuses to check a feed unless `--feed-key` names a key.
pub const RELEASE_PUBLIC_KEY_HEX: &str = "0000000000000000000000000000000000000000000000000000000000000000";

pub fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

pub fn hex_decode(text: &str) -> Option<Vec<u8>> {
    let t = text.trim();
    if !t.len().is_multiple_of(2) || !t.is_ascii() {
        return None;
    }
    (0..t.len()).step_by(2).map(|i| u8::from_str_radix(&t[i..i + 2], 16).ok()).collect()
}

/// A verifying key from 64 hex digits.
pub fn parse_public_key(hex: &str) -> Result<VerifyingKey> {
    let bytes = hex_decode(hex).ok_or_else(|| Error::BadKey("not hexadecimal".into()))?;
    let array: [u8; 32] = bytes.try_into().map_err(|_| Error::BadKey("a key is 32 bytes (64 hex digits)".into()))?;
    VerifyingKey::from_bytes(&array).map_err(|e| Error::BadKey(e.to_string()))
}

/// The keys that may sign a feed: `override_hex` when it is given, otherwise the compiled-in release key;
/// plus the keys that an earlier verified feed named as next keys.
pub fn trusted_keys(override_hex: Option<&str>, stored_next: &[String]) -> Result<Vec<VerifyingKey>> {
    let mut keys = Vec::new();
    match override_hex {
        Some(hex) => keys.push(parse_public_key(hex)?),
        None => {
            if RELEASE_PUBLIC_KEY_HEX.bytes().all(|b| b == b'0') {
                if stored_next.is_empty() {
                    return Err(Error::KeyNotSet);
                }
            } else {
                keys.push(parse_public_key(RELEASE_PUBLIC_KEY_HEX)?);
            }
        }
    }
    for hex in stored_next {
        if let Ok(k) = parse_public_key(hex) {
            keys.push(k);
        }
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        let b = [0u8, 1, 0xab, 0xff];
        assert_eq!(hex_decode(&hex_encode(&b)).unwrap(), b);
        assert!(hex_decode("abc").is_none());
        assert!(hex_decode("zz").is_none());
    }

    #[test]
    fn placeholder_is_refused_without_override() {
        assert!(matches!(trusted_keys(None, &[]), Err(Error::KeyNotSet)));
    }

    #[test]
    fn override_replaces_the_compiled_key() {
        let k = crate::testkit::TestKey::new(1);
        let keys = trusted_keys(Some(&k.public_hex()), &[]).unwrap();
        assert_eq!(keys.len(), 1);
    }
}
